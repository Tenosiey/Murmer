//! Who may do and see what: the server's one enforcement point.
//!
//! Role permissions, per-channel overrides, hierarchy and channel visibility
//! are all resolved here, from the role state in memory. Handlers and the bot
//! API ask these functions; nothing else decides, and the client's copy of
//! the rules is cosmetic. `docs/permissions.md` has the whole model.

use super::helpers::{lookup_user_key, sync_sfu};
use crate::channel_overrides::ChannelKind;
use crate::permissions::{self, Permissions};
use crate::{AppState, db};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::error;

/// A user's effective permission mask: the union of the default `@everyone`
/// role and every role assigned to them. Holding [`permissions::ADMINISTRATOR`] expands to
/// the full permission set. Every authorization check funnels through this so
/// the in-memory role state is the single source of truth; per-channel
/// overrides are layered on top by [`channel_permissions`].
pub async fn effective_permissions(state: &Arc<AppState>, user: &str) -> Permissions {
    // Lock order is always role_defs before user_roles; keep it consistent
    // with `top_position` to avoid deadlocks.
    let defs = state.role_defs.lock().await;
    let mut mask = defs
        .values()
        .find(|d| d.is_default)
        .map(|d| d.permissions)
        .unwrap_or(0);
    {
        let assignments = state.user_roles.lock().await;
        if let Some(ids) = assignments.get(user) {
            for id in ids {
                if let Some(def) = defs.get(id) {
                    mask |= def.permissions;
                }
            }
        }
    }
    if mask & permissions::ADMINISTRATOR != 0 {
        permissions::ALL
    } else {
        mask
    }
}

/// Whether `user` is authorised for `required`.
///
/// Every permission is role-gated. Channel and wiki management used to be
/// open to everyone on a server without `ADMIN_TOKEN`, and since managing
/// channels also means seeing every private one and holding every encrypted
/// channel's key, that fallback made private and encrypted channels protect
/// nothing on the default deployment.
pub async fn has_permission(state: &Arc<AppState>, user: &str, required: Permissions) -> bool {
    permissions::mask_allows(effective_permissions(state, user).await, required)
}

/// A user's hierarchy position: the highest `position` among their roles, with
/// the default role's position as the floor. Administrators sit above everyone
/// (used so moderation and role management require strictly outranking the
/// target). Returns [`i64::MAX`] for administrators.
///
/// The target of a ban or a role change is often offline, and `user_roles`
/// only holds the accounts that connected since the server started. Reading
/// an absent entry as "no roles" put every such Owner at the bottom of the
/// hierarchy, where any moderator outranked them — so a user missing from
/// memory is resolved from the database instead.
pub async fn top_position(state: &Arc<AppState>, user: &str) -> i64 {
    let loaded = state.user_roles.lock().await.get(user).cloned();
    let ids = match loaded {
        Some(ids) => ids,
        None => match lookup_user_key(state, user).await {
            Some(key) => match db::get_user_role_ids(&state.db, &key).await {
                Ok(ids) => ids,
                // Only an offline target gets here (a requester is always
                // loaded), so failing closed means "nobody outranks them".
                Err(e) => {
                    error!("Failed to load the roles of {user}: {e}");
                    return i64::MAX;
                }
            },
            None => Vec::new(),
        },
    };

    let defs = state.role_defs.lock().await;
    let default = defs.values().find(|d| d.is_default);
    let mut pos = default.map(|d| d.position).unwrap_or(0);
    let mut is_admin = default
        .map(|d| d.permissions & permissions::ADMINISTRATOR != 0)
        .unwrap_or(false);
    for def in ids.iter().filter_map(|id| defs.get(id)) {
        pos = pos.max(def.position);
        if def.permissions & permissions::ADMINISTRATOR != 0 {
            is_admin = true;
        }
    }
    if is_admin { i64::MAX } else { pos }
}

/// A user's effective permission mask **within a specific channel**: the
/// server-wide mask with the channel's overrides applied. Administrators bypass
/// overrides entirely. Server-wide only for non-channel checks; this is the
/// entry point for every per-channel gate.
pub async fn channel_permissions(
    state: &Arc<AppState>,
    user: &str,
    kind: ChannelKind,
    channel_id: i32,
) -> Permissions {
    let base = effective_permissions(state, user).await;
    // A call has exactly two members and no overrides: its parties may see
    // and talk in it, and nobody else holds anything there, administrators
    // included. Their role cannot open somebody's private conversation.
    if is_call(kind, channel_id) {
        return if call_party(state, user, channel_id).await {
            base | permissions::VIEW_CHANNELS | permissions::SEND_MESSAGES
        } else {
            0
        };
    }
    if base & permissions::ADMINISTRATOR != 0 {
        return permissions::ALL;
    }

    let overrides = {
        let map = state.channel_overrides.lock().await;
        match map.get(&(kind, channel_id)) {
            Some(set) => set.clone(),
            None => return base,
        }
    };

    let role_ids: Vec<i64> = {
        let assignments = state.user_roles.lock().await;
        assignments.get(user).cloned().unwrap_or_default()
    };
    let user_key = lookup_user_key(state, user).await;
    overrides.apply(base, &role_ids, user_key.as_deref())
}

/// Whether a voice channel id names a direct call. Call ids are handed out
/// counting down from -1 (`handlers/calls.rs`) while database rows count up
/// from 1, so the sign alone tells them apart.
pub fn is_call(kind: ChannelKind, channel_id: i32) -> bool {
    kind == ChannelKind::Voice && channel_id < 0
}

/// Whether `user` is one of the two parties to the call `channel_id`.
pub async fn call_party(state: &Arc<AppState>, user: &str, channel_id: i32) -> bool {
    state
        .calls
        .lock()
        .await
        .get(&channel_id)
        .is_some_and(|call| call.has_party(user))
}

/// Whether `user` may see a channel. Managers (server-wide
/// `MANAGE_CHANNELS`) and administrators always can, so they can administer private channels; everyone else needs
/// `VIEW_CHANNELS` after overrides.
pub async fn can_view_channel(
    state: &Arc<AppState>,
    user: &str,
    kind: ChannelKind,
    channel_id: i32,
) -> bool {
    if is_call(kind, channel_id) {
        return call_party(state, user, channel_id).await;
    }
    if has_permission(state, user, permissions::MANAGE_CHANNELS).await {
        return true;
    }
    channel_permissions(state, user, kind, channel_id).await & permissions::VIEW_CHANNELS != 0
}

/// Whether `user` holds `required` within a channel (e.g. `SEND_MESSAGES`).
pub async fn has_channel_permission(
    state: &Arc<AppState>,
    user: &str,
    kind: ChannelKind,
    channel_id: i32,
    required: Permissions,
) -> bool {
    permissions::mask_allows(
        channel_permissions(state, user, kind, channel_id).await,
        required,
    )
}

/// Whether a text channel stores its messages end-to-end encrypted. Read from
/// the database on every call; the flag only changes through
/// `set-channel-e2ee`, which is a manager action, not a hot path.
pub async fn channel_is_e2ee(state: &Arc<AppState>, channel_id: i32) -> bool {
    db::get_channel_by_id(&state.db, channel_id)
        .await
        .is_some_and(|record| record.e2ee)
}

/// Every account that may currently see a channel, paired with the identity
/// key its messages must be encrypted to.
///
/// This is the membership roster clients wrap the channel key for. It is
/// derived from the same permission check that gates reading the channel, so
/// "who can see it" and "who can decrypt it" cannot drift apart — a member the
/// server hides from the roster simply never receives a wrap. Users without a
/// key binding (bots) are skipped: they have nothing to encrypt to.
pub async fn channel_members(state: &Arc<AppState>, channel_id: i32) -> Vec<(String, String)> {
    let known: Vec<String> = {
        let users = state.known_users.lock().await;
        users.iter().cloned().collect()
    };
    let mut members = Vec::new();
    for user in known {
        if !can_view_channel(state, &user, ChannelKind::Text, channel_id).await {
            continue;
        }
        if let Some(key) = lookup_user_key(state, &user).await {
            members.push((user, key));
        }
    }
    members.sort();
    members
}

/// Whether a channel is private (its `@everyone` override denies View), read
/// from the in-memory cache. Used to mark channels with a lock and to hide
/// them from anonymous viewers.
pub async fn channel_is_private(state: &Arc<AppState>, kind: ChannelKind, channel_id: i32) -> bool {
    if is_call(kind, channel_id) {
        return true;
    }
    let map = state.channel_overrides.lock().await;
    map.get(&(kind, channel_id))
        .map(|set| set.restricts_view())
        .unwrap_or(false)
}

/// Whether a (possibly anonymous) connection may see a channel. Named users go
/// through the full override resolution; a keyless anonymous connection only
/// sees non-private channels.
pub async fn user_can_see_channel(
    state: &Arc<AppState>,
    user: Option<&str>,
    kind: ChannelKind,
    channel_id: i32,
) -> bool {
    match user {
        Some(u) => can_view_channel(state, u, kind, channel_id).await,
        None => !channel_is_private(state, kind, channel_id).await,
    }
}

/// Discard every connection's memoised channel visibility.
///
/// Called from the three broadcasts that announce a change to the inputs of
/// [`user_can_see_channel`] — channel overrides, role definitions and role
/// assignments — so a mutation cannot reach clients without also invalidating
/// the server's memo. See [`AppState::visibility_epoch`]. The SFU's idea of
/// who may talk is rebuilt from the same inputs, so it is refreshed here too.
pub fn invalidate_channel_visibility(state: &Arc<AppState>) {
    // Release pairs with the Acquire load in `VisibilityCache`: a connection
    // that observes the new epoch also observes the mutation that caused it.
    state
        .visibility_epoch
        .fetch_add(1, std::sync::atomic::Ordering::Release);

    // The same inputs decide who may talk, and on the SFU that is enforced:
    // a member who just lost Talk must stop being forwarded now, not at the
    // channel's next join or leave.
    if state.sfu.is_some() {
        let state = Arc::clone(state);
        tokio::spawn(async move {
            let occupied: Vec<i32> = state
                .voice_channels
                .lock()
                .await
                .iter()
                .filter(|(_, info)| !info.users.is_empty())
                .map(|(id, _)| *id)
                .collect();
            for channel_id in occupied {
                sync_sfu(&state, channel_id).await;
            }
        });
    }
}

/// One connection's memo of which channels it may receive frames for.
///
/// Resolving that answer means locking `channel_overrides`, `role_defs`,
/// `user_roles` and `user_keys` and re-applying the override set — work the
/// fan-out filter used to redo once per recipient for every frame scoped to a
/// restricted channel. The inputs only move on the changes that bump
/// [`AppState::visibility_epoch`], so each connection can resolve a channel
/// once and reuse the answer until then.
///
/// This is a memo of the enforcement point, not a second one: every entry is
/// produced by [`user_can_see_channel`], and a moved epoch or a change of
/// account throws the whole table away rather than trying to repair it.
#[derive(Default)]
pub struct VisibilityCache {
    /// The account the entries were resolved for; `None` while anonymous. A
    /// connection starts anonymous and is named by `presence`, and the two
    /// answer differently — an anonymous viewer sees every non-private
    /// channel, a named one only what its roles allow.
    user: Option<String>,
    /// The epoch the entries were resolved at.
    epoch: u64,
    answers: HashMap<(ChannelKind, i32), bool>,
}

impl VisibilityCache {
    /// Whether this connection may receive frames scoped to a channel,
    /// resolving and remembering the answer the first time it is asked.
    ///
    /// A channel with no overrides at all reaches everyone. That fast path is
    /// the reason the filter is cheap in the common case, and it is cached
    /// alongside the resolved answers so an unrestricted channel stops
    /// locking `channel_overrides` per frame as well.
    pub async fn can_receive(
        &mut self,
        state: &Arc<AppState>,
        user: Option<&str>,
        kind: ChannelKind,
        channel_id: i32,
    ) -> bool {
        let epoch = state
            .visibility_epoch
            .load(std::sync::atomic::Ordering::Acquire);
        if self.epoch != epoch || self.user.as_deref() != user {
            self.answers.clear();
            self.epoch = epoch;
            self.user = user.map(str::to_owned);
        }
        if let Some(&allowed) = self.answers.get(&(kind, channel_id)) {
            return allowed;
        }
        // A call has no overrides, so the fast path would hand it to everyone.
        let restricted = is_call(kind, channel_id)
            || state
                .channel_overrides
                .lock()
                .await
                .contains_key(&(kind, channel_id));
        let allowed = !restricted || user_can_see_channel(state, user, kind, channel_id).await;
        self.answers.insert((kind, channel_id), allowed);
        allowed
    }
}
