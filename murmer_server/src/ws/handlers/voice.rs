//! Voice channels: joining and leaving, mute state, the hand-over to the
//! embedded SFU, and the checks that keep call signaling inside a channel.
//!
//! Screen shares and cameras ride on a voice session, so the bookkeeping for
//! both (the "tiles") lives here and ends with it. The frames that start and
//! stop them are dispatched in `mod.rs`.

use super::{hands, stats};
use crate::AppState;
use crate::channel_overrides::ChannelKind;
use crate::ws::{access::*, errors, helpers::*, validation::*};
use axum::extract::ws::{Message, WebSocket};
use futures::stream::SplitSink;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{debug, info};

/// Relay a WebRTC signaling frame to the single peer it names.
///
/// Offers, answers and ICE candidates concern exactly two peers and every one
/// of them carries the recipient in `target`; clients have always discarded
/// the ones addressed to someone else. Broadcasting them therefore cost every
/// connected client a socket write and a parse per frame, which during the
/// candidate exchange of a mesh call is the bulk of the server's work. The
/// sender is still verified by the caller, so this only narrows who a frame
/// reaches — it never widens it.
pub(super) async fn relay_to_target(state: &Arc<AppState>, v: &Value, frame: crate::Frame) {
    let Some(target) = v.get("target").and_then(|t| t.as_str()) else {
        debug!("dropping signaling frame without a target");
        return;
    };
    if !send_to_user(state, target, frame).await {
        debug!("signaling target {target} has no open connection");
    }
}

/// Whether a frame's `channelId` is the voice channel this connection is in.
/// A screen share or camera is announced to that channel's members, so
/// without this anyone could post one into any channel, private ones
/// included, where it would sit as a tile that never connects.
pub(super) fn names_own_voice_channel(v: &Value, voice_channel: Option<i32>) -> bool {
    voice_channel.is_some() && i32_field(v, "channelId") == voice_channel
}

/// Whether a signaling frame stays inside the sender's voice channel: it
/// names the channel this connection joined, and its `target` sits in that
/// channel too.
///
/// A client answers any offer that names its own channel, and the sender
/// writes that field. Without this check a member who may not join a private
/// call could offer to someone inside it and receive their microphone and
/// camera, or offer to a sharer and receive their screen. Watching a share
/// already requires being in its voice channel, so screen-share signaling
/// is held to the same rule.
pub(super) async fn signals_within_own_voice_channel(
    state: &Arc<AppState>,
    v: &Value,
    voice_channel: Option<i32>,
) -> bool {
    let (Some(channel), Some(target)) = (voice_channel, v.get("target").and_then(|t| t.as_str()))
    else {
        return false;
    };
    names_own_voice_channel(v, voice_channel)
        && state
            .voice_channels
            .lock()
            .await
            .get(&channel)
            .is_some_and(|info| info.users.contains(target))
}

pub(super) async fn handle_voice_join(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    voice_channel: &mut Option<i32>,
    user_name: &Option<String>,
) {
    let Some(u) = user_name.as_deref() else {
        return;
    };
    if let Some(ch_id) = i32_field(v, "channelId") {
        // A private voice channel is join-gated by View (see + join).
        if !can_view_channel(state, u, ChannelKind::Voice, ch_id).await {
            return;
        }
        let mut map = state.voice_channels.lock().await;
        let Some(entry) = map.get(&ch_id) else {
            return;
        };
        // Capacity is decided before the user is pulled out of whatever
        // channel they are in, so a full target leaves them where they were
        // instead of dropping them out of voice entirely.
        if !crate::security::voice_channel_has_room(&entry.users, u, entry.user_limit) {
            drop(map);
            info!("voice channel {ch_id} is full; refused join from {u}");
            send_error(sender, errors::VOICE_CHANNEL_FULL).await;
            return;
        }
        let left: Vec<i32> = map
            .iter_mut()
            .filter_map(|(id, info)| (*id != ch_id && info.users.remove(u)).then_some(*id))
            .collect();
        if let Some(entry) = map.get_mut(&ch_id) {
            entry.users.insert(u.to_string());
            // A member who asked to stay off the mesh takes the whole call
            // onto the SFU: in a mesh the others would still learn their
            // address. Set before `broadcast_voice` decides the mode, so the
            // joiner never meets the mesh at all.
            if v.get("viaServer").and_then(Value::as_bool) == Some(true) {
                entry.sticky = true;
            }
        }
        *voice_channel = Some(ch_id);
        drop(map);
        // The channel they switched out of shrank too, and its mode follows
        // its headcount.
        for old in left {
            broadcast_voice(state, old).await;
        }
        // Switching channels: a hand raised in the old one does not follow.
        if state
            .voice_hands
            .lock()
            .await
            .get(u)
            .is_some_and(|(ch, _)| *ch != ch_id)
        {
            hands::lower_hand(state, u).await;
        }
        stats::note_voice_join(state, u).await;
        broadcast_voice(state, ch_id).await;
        let msg = serde_json::json!({
            "type": "voice-join",
            "user": u,
            "channelId": ch_id,
        });
        broadcast(state, &msg);

        // Tell the joiner whether they may speak here (Talk = SEND in the
        // channel). On the mesh, audio is peer-to-peer, so the client
        // enforces this by disabling its microphone; on the SFU the server
        // also stops forwarding it (`sync_sfu`).
        // The channel's mode rides along, so a joiner never builds a mesh it
        // is about to tear down.
        let (mode, user_limit) = state
            .voice_channels
            .lock()
            .await
            .get(&ch_id)
            .map(|info| (info.mode, info.user_limit))
            .unwrap_or_default();
        let can_speak = has_channel_permission(
            state,
            u,
            ChannelKind::Voice,
            ch_id,
            crate::permissions::SEND_MESSAGES,
        )
        .await;
        let perms = serde_json::json!({
            "type": "voice-permissions",
            "channelId": ch_id,
            "canSpeak": can_speak,
            "mode": mode,
            "slots": sfu_slots(user_limit),
        });
        send_json(sender, &perms).await;

        send_voice_channel_state(state, sender, ch_id).await;
    }
}

/// Handle `sfu-offer`: hand a member's one-time SFU offer to the SFU task,
/// which answers with `sfu-answer` and then keeps them posted with
/// `sfu-slots`.
///
/// Only from a member of the channel the frame names, and only while that
/// channel is in SFU mode: the server, not the client, decides which
/// channels cost it bandwidth. Anything else is refused with
/// `sfu-offer-rejected` rather than ignored, so a client that got out of
/// step with the mode hears about it.
pub(super) async fn handle_sfu_offer(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    voice_channel: Option<i32>,
    user_name: &Option<String>,
) {
    let (Some(user), Some(sfu)) = (user_name.as_deref(), &state.sfu) else {
        send_error(sender, errors::SFU_OFFER_REJECTED).await;
        return;
    };
    let Some(sdp) = v.get("sdp").and_then(|s| s.as_str()) else {
        send_error(sender, errors::SFU_OFFER_REJECTED).await;
        return;
    };
    let channel = voice_channel.filter(|_| names_own_voice_channel(v, voice_channel));
    let slots = match channel {
        Some(ch_id) => state
            .voice_channels
            .lock()
            .await
            .get(&ch_id)
            .filter(|info| info.mode == crate::VoiceMode::Sfu && info.users.contains(user))
            .map(|info| sfu_slots(info.user_limit)),
        None => None,
    };
    match (channel, slots) {
        (Some(ch_id), Some(slots)) => sfu.offer(user, ch_id, sdp.to_string(), slots),
        _ => send_error(sender, errors::SFU_OFFER_REJECTED).await,
    }
}

/// Handle `sfu-screen-offer`: a screen share connection to the SFU, either
/// the sharer publishing (`sharer` is themselves) or a viewer pulling that
/// share from the server instead of from the sharer.
///
/// The same gate as a mesh `screenshare-offer`, which it replaces in SFU
/// mode: both ends in the sender's own voice channel. On top of that the
/// channel must be in SFU mode and the share announced (`screenshare-start`),
/// so nobody makes the server carry a share that does not exist. A refusal
/// is silent, as a refused `screenshare-offer` is; the client's repair and
/// the share's `screenshare-stop` already cover every honest way to get here.
pub(super) async fn handle_sfu_screen_offer(
    state: &Arc<AppState>,
    v: &Value,
    voice_channel: Option<i32>,
    user_name: &Option<String>,
) {
    let (Some(user), Some(sfu), Some(ch_id)) = (user_name.as_deref(), &state.sfu, voice_channel)
    else {
        return;
    };
    let (Some(sdp), Some(sharer)) = (
        v.get("sdp").and_then(|s| s.as_str()),
        v.get("sharer").and_then(|s| s.as_str()),
    ) else {
        return;
    };
    if !names_own_voice_channel(v, voice_channel) {
        return;
    }
    let in_sfu_mode = state
        .voice_channels
        .lock()
        .await
        .get(&ch_id)
        .is_some_and(|info| {
            info.mode == crate::VoiceMode::Sfu
                && info.users.contains(user)
                && info.users.contains(sharer)
        });
    let announced = state
        .active_screen_shares
        .lock()
        .await
        .get(&ch_id)
        .is_some_and(|sharers| sharers.contains(sharer));
    if in_sfu_mode && announced {
        sfu.offer_screen(user, sharer, ch_id, sdp.to_string());
    }
}

/// `voice-p2p-failed`: a mesh pair in the sender's channel could not
/// connect, so the channel moves to the SFU and stays there until it empties
/// (`sticky`). This is what replaced TURN as the relay of last resort.
///
/// Any member may do this to their own channel, with no permission bit: the
/// cost is server bandwidth for a call they are in, no more than inviting
/// enough friends to cross the threshold. Both ends of the pair must be in
/// that channel, so nobody can push a call they are not part of. With the
/// SFU off there is nowhere to move to, and the frame is ignored.
pub(super) async fn handle_voice_p2p_failed(
    state: &Arc<AppState>,
    v: &Value,
    voice_channel: Option<i32>,
    user_name: &Option<String>,
) {
    let (Some(user), Some(ch_id), Some(_)) = (user_name.as_deref(), voice_channel, &state.sfu)
    else {
        return;
    };
    let Some(target) = v.get("target").and_then(|t| t.as_str()) else {
        return;
    };
    if !names_own_voice_channel(v, voice_channel) || target == user {
        return;
    }
    let newly_sticky = {
        let mut vc = state.voice_channels.lock().await;
        match vc.get_mut(&ch_id) {
            Some(info)
                if !info.sticky && info.users.contains(user) && info.users.contains(target) =>
            {
                info.sticky = true;
                true
            }
            _ => false,
        }
    };
    if newly_sticky {
        info!(
            channel = ch_id,
            "mesh pair failed; voice channel moves to the SFU"
        );
        broadcast_voice(state, ch_id).await;
    }
}

pub(super) async fn handle_voice_leave(
    state: &Arc<AppState>,
    v: &Value,
    voice_channel: &mut Option<i32>,
    user_name: &Option<String>,
) {
    let Some(u) = user_name.as_deref() else {
        return;
    };
    if let Some(ch_id) = i32_field(v, "channelId") {
        let mut map = state.voice_channels.lock().await;
        if let Some(info) = map.get_mut(&ch_id) {
            info.users.remove(u);
        }
        drop(map);
        state.voice_mutes.lock().await.remove(u);
        hands::lower_hand(state, u).await;
        stats::flush_voice_session(state, u).await;
        stats::flush_screenshare_session(state, u).await;
        end_tiles_for_user(state, u).await;
        broadcast_voice(state, ch_id).await;
        if *voice_channel == Some(ch_id) {
            *voice_channel = None;
        }
        let msg = serde_json::json!({
            "type": "voice-leave",
            "user": u,
            "channelId": ch_id,
        });
        broadcast(state, &msg);
    }
}

/// Screen shares and cameras are both a set of users per voice channel,
/// switched by a start/stop frame and snapshotted for whoever joins. These
/// functions serve both maps.
pub(super) type Tiles = Mutex<HashMap<i32, HashSet<String>>>;

/// Record the tile a checked start frame announces.
pub(super) async fn tile_start(tiles: &Tiles, v: &Value) {
    let (Some(user), Some(ch_id)) = (
        v.get("user").and_then(|u| u.as_str()),
        i32_field(v, "channelId"),
    ) else {
        return;
    };
    tiles
        .lock()
        .await
        .entry(ch_id)
        .or_default()
        .insert(user.to_string());
}

/// Drop the tile a checked stop frame names.
pub(super) async fn tile_stop(tiles: &Tiles, v: &Value) {
    let (Some(user), Some(ch_id)) = (
        v.get("user").and_then(|u| u.as_str()),
        i32_field(v, "channelId"),
    ) else {
        return;
    };
    let mut map = tiles.lock().await;
    if let Some(set) = map.get_mut(&ch_id) {
        set.remove(user);
        if set.is_empty() {
            map.remove(&ch_id);
        }
    }
}

/// End every screen share and camera owned by `user` and announce each end
/// to all clients. Neither can outlive the voice session that carries it, so
/// this runs on voice-leave and on disconnect; a well-behaved client sends
/// the explicit stop first, in which case this is a no-op.
pub(super) async fn end_tiles_for_user(state: &Arc<AppState>, user: &str) {
    for (tiles, stop_type) in [
        (&state.active_screen_shares, "screenshare-stop"),
        (&state.active_webcams, "webcam-stop"),
    ] {
        let channels: Vec<i32> = {
            let mut map = tiles.lock().await;
            let channels: Vec<i32> = map
                .iter()
                .filter(|(_, users)| users.contains(user))
                .map(|(ch_id, _)| *ch_id)
                .collect();
            for ch_id in &channels {
                if let Some(set) = map.get_mut(ch_id) {
                    set.remove(user);
                    if set.is_empty() {
                        map.remove(ch_id);
                    }
                }
            }
            channels
        };
        for ch_id in channels {
            broadcast(
                state,
                &serde_json::json!({ "type": stop_type, "user": user, "channelId": ch_id }),
            );
        }
    }
}

/// Send a voice channel's member state to one client that just joined it or
/// fell behind: the screen shares and cameras already on, the mutes and the
/// raised hands.
pub(super) async fn send_voice_channel_state(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    ch_id: i32,
) {
    for (tiles, frame_type) in [
        (&state.active_screen_shares, "screenshare-active"),
        (&state.active_webcams, "webcam-active"),
    ] {
        let users: Vec<String> = tiles
            .lock()
            .await
            .get(&ch_id)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        if !users.is_empty() {
            send_json(
                sender,
                &serde_json::json!({ "type": frame_type, "channelId": ch_id, "users": users }),
            )
            .await;
        }
    }
    send_voice_mutes(state, sender, ch_id).await;
    hands::send_voice_hands(state, sender, ch_id).await;
}

/// Record the sender's voice mute state (microphone / output) and tell
/// their voice channel. The outgoing frame is rebuilt from the checked
/// fields rather than relayed, so nothing else a client adds travels with
/// it, and it is scoped to the channel so members who cannot see a private
/// voice channel do not learn who sits in it.
pub(super) async fn handle_voice_mute(
    state: &Arc<AppState>,
    v: &Value,
    user_name: &Option<String>,
    voice_channel: Option<i32>,
) {
    let (Some(user), Some(ch_id)) = (user_name.as_deref(), voice_channel) else {
        return;
    };
    // Only into the channel the connection actually sits in, as for
    // `voice-hand`: the route follows `channelId`.
    if !names_own_voice_channel(v, voice_channel) {
        return;
    }
    let mic_muted = v.get("micMuted").and_then(|m| m.as_bool()).unwrap_or(false);
    let output_muted = v
        .get("outputMuted")
        .and_then(|m| m.as_bool())
        .unwrap_or(false);
    state
        .voice_mutes
        .lock()
        .await
        .insert(user.to_string(), (mic_muted, output_muted));
    broadcast(
        state,
        &serde_json::json!({
            "type": "voice-mute",
            "user": user,
            "channelId": ch_id,
            "micMuted": mic_muted,
            "outputMuted": output_muted,
        }),
    );
}

/// Send the current mute states of everyone in a voice channel to a single client.
pub(super) async fn send_voice_mutes(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    channel_id: i32,
) {
    let members: HashSet<String> = {
        let channels = state.voice_channels.lock().await;
        channels
            .get(&channel_id)
            .map(|info| info.users.clone())
            .unwrap_or_default()
    };
    if members.is_empty() {
        return;
    }
    let states: serde_json::Map<String, Value> = {
        let mutes = state.voice_mutes.lock().await;
        members
            .iter()
            .filter_map(|user| {
                mutes.get(user).map(|(mic, output)| {
                    (
                        user.clone(),
                        serde_json::json!({ "micMuted": mic, "outputMuted": output }),
                    )
                })
            })
            .collect()
    };
    if states.is_empty() {
        return;
    }
    send_json(
        sender,
        &serde_json::json!({
            "type": "voice-mute-active",
            "channelId": channel_id,
            "states": states,
        }),
    )
    .await;
}

/// Send the ICE servers for WebRTC to a single client, right after
/// authentication. Voice and screen share build every peer connection from
/// this, so the operator — not a URL compiled into the client — decides whom
/// a call contacts. The shape is `RTCConfiguration.iceServers`, so the client
/// can pass it through.
///
/// `sfu` says whether calls here can go through the server at all (`off`,
/// `auto`) or always do (`only`), so the client can tell a member whether
/// their "always via server" setting is honoured or already enforced.
pub(super) async fn send_ice_config(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
) {
    let ice_servers: Vec<Value> = state
        .stun_servers
        .iter()
        .map(|url| serde_json::json!({ "urls": url }))
        .collect();
    let sfu = match state.sfu_thresholds {
        None => "off",
        Some(t) if t.always() => "only",
        Some(_) => "auto",
    };
    send_json(
        sender,
        &serde_json::json!({ "type": "ice-config", "iceServers": ice_servers, "sfu": sfu }),
    )
    .await;
}

/// End `user`'s voice session: bank its time, take them out of their
/// channel, and stop the screen shares and cameras that rode on it.
pub(super) async fn end_voice_session(state: &Arc<AppState>, user: &str) {
    stats::flush_voice_session(state, user).await;
    stats::flush_screenshare_session(state, user).await;

    let left = state
        .voice_channels
        .lock()
        .await
        .iter_mut()
        .find_map(|(id, info)| info.users.remove(user).then_some(*id));
    if let Some(ch_id) = left {
        broadcast_voice(state, ch_id).await;
    }

    state.voice_mutes.lock().await.remove(user);
    hands::lower_hand(state, user).await;
    end_tiles_for_user(state, user).await;
}
