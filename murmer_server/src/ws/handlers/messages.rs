//! Handlers for chat messages, message deletion, editing, forwarding,
//! reactions, poll votes, history and search.
//!
//! A poll is a chat message with a `poll` field listing its options; the
//! question is the text. The server keeps the votes, one per account, and
//! sends the whole tally to the channel on every change (`poll-update`).
//! Encrypted channels refuse polls, since counting votes means seeing them.
//!
//! A search may carry `filters` (author, has-a-file, a date window) next to
//! its words; see [`search_filters`]. A filter alone is a whole search.
//!
//! A chat frame may carry a `mentions` field naming groups to ping — `@here`
//! and roles. Recipients ping on that field alone, never on the text, so it
//! is authorized here against `MENTION_GROUPS` and rebuilt from known parts;
//! see [`group_mentions`]. Every other path that stores a message body (a
//! scheduled message, a forward) drops it, because none of them re-checks the
//! permission at the moment the message is posted.
//!
//! A moderator can purge the newest messages of the channel they are in
//! (`purge-channel-messages`, the client's `/purge`): the same permission
//! as deleting someone else's message, applied up to [`MAX_PURGE_COUNT`]
//! at a time, and audited because it is a moderation action in bulk.
//!
//! Forwarding is the odd one out: the copy is made *here*, from the row the
//! server stored, so that the original author's name on it is not something
//! the sender could write. The rules it has to clear live in
//! [`crate::ws::message_body::prepare_forward`], and `docs/features.md` records
//! why each refusal exists.

use crate::channel_overrides::ChannelKind;
use crate::ws::{
    access::*,
    constants::*,
    errors,
    helpers::*,
    message_body::*,
    validation::{history_limit, i32_field, is_emoji_shortcode, is_valid_reaction_key},
};
use crate::{AppState, db, security};
use axum::extract::ws::{Message, WebSocket};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures::stream::SplitSink;
use serde_json::Value;
use std::sync::Arc;
use tracing::error;

/// Whether `user` may see a specific text channel, applying per-channel
/// overrides. Users who cannot see a channel receive no history/pins and are
/// never subscribed to its broadcast.
async fn can_view_text(state: &Arc<AppState>, user_name: &Option<String>, channel_id: i32) -> bool {
    match user_name.as_deref() {
        Some(user) => can_view_channel(state, user, ChannelKind::Text, channel_id).await,
        None => false,
    }
}

/// Read and shape-check a message's `enc` object — the sealed envelope of an
/// encrypted channel. The plaintext inside is a JSON object holding the
/// message's text, attachment and reply preview, so the server can say nothing
/// about it beyond "this is base64 of a plausible size".
///
/// Returns the rebuilt `enc` value, so the stored frame carries known fields
/// only and a client cannot smuggle anything extra alongside the ciphertext.
/// `max_plaintext` is the server's configured message length limit — the
/// ciphertext is bounded by it just as plaintext is, which is the only length
/// rule that survives encryption.
fn sealed_message(v: &Value, max_plaintext: usize) -> Result<Value, &'static str> {
    let Some(enc) = v.get("enc") else {
        return Err(errors::CHANNEL_REQUIRES_ENCRYPTION);
    };
    let (Some(epoch), Some(nonce), Some(ciphertext)) = (
        enc.get("epoch").and_then(|e| e.as_i64()),
        enc.get("nonce").and_then(|n| n.as_str()),
        enc.get("ciphertext").and_then(|c| c.as_str()),
    ) else {
        return Err(errors::INVALID_ENCRYPTED_MESSAGE);
    };
    if !(1..=MAX_CHANNEL_KEY_EPOCH).contains(&epoch) {
        return Err(errors::INVALID_ENCRYPTED_MESSAGE);
    }
    match validate_sealed_payload(nonce, ciphertext, max_plaintext) {
        Ok(()) => {}
        Err(SealedPayloadError::TooLong) => return Err(errors::MESSAGE_TOO_LONG),
        Err(SealedPayloadError::Malformed) => return Err(errors::INVALID_ENCRYPTED_MESSAGE),
    }
    Ok(serde_json::json!({
        "epoch": epoch,
        "nonce": nonce,
        "ciphertext": ciphertext,
    }))
}

/// Handle channel join and load initial history.
pub(super) async fn handle_join(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: &mut i32,
    chan_tx: &mut tokio::sync::broadcast::Sender<crate::Frame>,
    chan_rx: &mut tokio::sync::broadcast::Receiver<crate::Frame>,
    user_name: &Option<String>,
) {
    if let Some(ch_id) = i32_field(v, "channelId") {
        // Refuse to switch to a channel the user cannot see, so a non-viewer is
        // never even subscribed to the channel's live broadcast.
        if !can_view_text(state, user_name, ch_id).await {
            return;
        }
        *channel_id = ch_id;
        *chan_tx = get_or_create_channel(state, *channel_id).await;
        *chan_rx = chan_tx.subscribe();
        db::send_history(&state.db, sender, *channel_id, None, DEFAULT_HISTORY_LIMIT).await;
        super::pins::send_pins(state, sender, *channel_id).await;
        super::wiki::send_wiki_index(state, sender, *channel_id).await;
    }
}

pub(super) async fn handle_load_history(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    if !can_view_text(state, user_name, channel_id).await {
        return;
    }
    let before = v.get("before").and_then(|b| b.as_i64());
    let limit = history_limit(v.get("limit").and_then(|l| l.as_i64()));
    db::send_history(&state.db, sender, channel_id, before, limit).await;
}

/// Wiki page hits for a search, as client-facing JSON. Errors are logged and
/// reported as "no pages" so a broken wiki index cannot swallow the message
/// results the user actually asked for.
async fn search_wiki_hits(
    state: &Arc<AppState>,
    channel_id: i32,
    query: &str,
    limit: i64,
) -> Vec<Value> {
    let limit = limit.min(MAX_WIKI_SEARCH_RESULTS);
    match db::search_wiki_pages(&state.db, channel_id, query, limit).await {
        Ok(hits) => hits
            .iter()
            .map(|hit| {
                serde_json::json!({
                    "slug": hit.slug,
                    "title": hit.title,
                    "snippet": hit.snippet,
                    "updatedBy": hit.updated_by,
                    "updatedAt": hit.updated_at,
                })
            })
            .collect(),
        Err(error) => {
            error!("Wiki search failed for channel {channel_id}: {error}");
            Vec::new()
        }
    }
}

/// Read a search frame's `filters` field. Every part is optional; a part
/// that is present but malformed is an error rather than ignored, because a
/// silently dropped `before:` answers a different question than the one the
/// user asked.
fn search_filters(v: &Value) -> Result<db::SearchFilters, &'static str> {
    let Some(raw) = v.get("filters").filter(|value| !value.is_null()) else {
        return Ok(db::SearchFilters::default());
    };
    let raw = raw.as_object().ok_or("Invalid search filters")?;
    let from = match raw.get("from") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if security::validate_user_name(name) => Some(name.clone()),
        Some(_) => return Err("Invalid from: filter"),
    };
    let has_file = match raw.get("hasFile") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err("Invalid has: filter"),
    };
    // Re-stamped in the server's own shape so the database can compare the
    // bound with stored timestamps as plain strings.
    let time = |key: &str| match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => DateTime::parse_from_rfc3339(text)
            .map(|at| Some(at.with_timezone(&Utc).to_rfc3339()))
            .map_err(|_| "Invalid date filter"),
        Some(_) => Err("Invalid date filter"),
    };
    Ok(db::SearchFilters {
        from,
        has_file,
        before: time("before")?,
        after: time("after")?,
    })
}

/// Handle search history request.
///
/// Answers with both the matching messages and the channel's matching wiki
/// pages: the two live in separate FTS indexes but are one search to the
/// user. A wiki index failure degrades to no page hits rather than failing
/// the whole search — the messages are the primary answer.
pub(super) async fn handle_search_history(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    let request_id = v.get("requestId").cloned().unwrap_or(Value::Null);
    let request_id_for_error = request_id.clone();

    let Some(raw_query) = v.get("query").and_then(|q| q.as_str()) else {
        let payload = serde_json::json!({
            "type": "search-error",
            "message": "missing-query",
            "requestId": request_id_for_error,
        });
        send_json(sender, &payload).await;
        return;
    };

    let filters = match search_filters(v) {
        Ok(filters) => filters,
        Err(message) => {
            let payload = serde_json::json!({
                "type": "search-error",
                "message": message,
                "requestId": request_id_for_error,
            });
            send_json(sender, &payload).await;
            return;
        }
    };

    let trimmed_query = raw_query.trim();
    if trimmed_query.is_empty() && filters == db::SearchFilters::default() {
        let payload = serde_json::json!({
            "type": "search-results",
            "requestId": request_id,
            "channelId": channel_id,
            "messages": [],
            "pages": [],
        });
        send_json(sender, &payload).await;
        return;
    }

    let channel_to_search = i32_field(v, "channelId").unwrap_or(channel_id);

    // The frame names the channel, so a client could ask about one it may not
    // see; a private channel's messages and wiki pages must not leak through
    // search any more than through history.
    if !can_view_text(state, user_name, channel_to_search).await {
        let payload = serde_json::json!({
            "type": "search-results",
            "requestId": request_id,
            "channelId": channel_to_search,
            "messages": [],
            "pages": [],
        });
        send_json(sender, &payload).await;
        return;
    }

    let mut limit = v
        .get("limit")
        .and_then(|l| l.as_i64())
        .unwrap_or(DEFAULT_HISTORY_LIMIT);
    limit = limit.clamp(1, MAX_SEARCH_RESULTS);

    match db::search_messages(&state.db, channel_to_search, trimmed_query, &filters, limit).await {
        Ok(rows) => {
            let messages = db::hydrate_messages(&state.db, rows, channel_to_search).await;

            // Wiki pages have no author, file or message time to filter on,
            // so a filtered search is about messages only.
            let pages = if filters == db::SearchFilters::default() {
                search_wiki_hits(state, channel_to_search, trimmed_query, limit).await
            } else {
                Vec::new()
            };

            let payload = serde_json::json!({
                "type": "search-results",
                "requestId": request_id,
                "channelId": channel_to_search,
                "messages": messages,
                "pages": pages,
            });
            send_json(sender, &payload).await;
        }
        Err(error) => {
            error!(
                "Search query failed for channel {channel_to_search} and user {:?}: {error}",
                user_name
            );
            let payload = serde_json::json!({
                "type": "search-error",
                "message": "Search failed",
                "requestId": request_id_for_error,
            });
            send_json(sender, &payload).await;
        }
    }
}

/// Read and authorize a `chat` frame's `mentions` field: the groups it pings.
///
/// The field is plaintext metadata even in an encrypted channel. That is the
/// trade that makes the permission enforceable there at all — the server
/// cannot read `@here` out of a ciphertext — and it reveals that a message
/// pinged a group, never what it said. Returns the rebuilt field, or `None`
/// when the frame pings no group; a malformed field or an unknown role is an
/// error rather than ignored, so a buggy client hears about it.
async fn group_mentions(
    state: &Arc<AppState>,
    v: &Value,
    user: &str,
) -> Result<Option<Value>, &'static str> {
    let Some(raw) = v.get("mentions").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let Some(raw) = raw.as_object() else {
        return Err(errors::INVALID_MENTIONS);
    };
    let here = match raw.get("here") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(here)) => *here,
        Some(_) => return Err(errors::INVALID_MENTIONS),
    };
    let mut roles: Vec<i64> = Vec::new();
    match raw.get("roles") {
        None | Some(Value::Null) => {}
        Some(Value::Array(ids)) => {
            let defs = state.role_defs.lock().await;
            for id in ids {
                let Some(id) = id.as_i64() else {
                    return Err(errors::INVALID_MENTIONS);
                };
                // `@everyone` is every member, offline ones included: pinging
                // it is not a role mention, and it is deliberately not offered.
                match defs.get(&id) {
                    Some(def) if !def.is_default => {
                        if !roles.contains(&id) {
                            roles.push(id);
                        }
                    }
                    _ => return Err(errors::INVALID_MENTIONS),
                }
            }
        }
        Some(_) => return Err(errors::INVALID_MENTIONS),
    }
    if !here && roles.is_empty() {
        return Ok(None);
    }
    if !has_permission(state, user, crate::permissions::MENTION_GROUPS).await {
        return Err(errors::GROUP_MENTION_DENIED);
    }
    Ok(Some(serde_json::json!({ "here": here, "roles": roles })))
}

/// Whether `user` may put a message into `channel_id` at all: the channel's
/// rules, the message rate limit and the mute list. Replies to the client with
/// the reason and returns `false` when they may not.
///
/// Shared with [`super::scheduled`], so writing a message for later clears
/// exactly the gate that writing one now does.
pub(super) async fn authorize_send(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    channel_id: i32,
    user: &str,
) -> bool {
    // Sending requires seeing the channel and holding SEND_MESSAGES within it
    // (per-channel overrides included). Enforced server-side so a client whose
    // permission was revoked cannot post by ignoring the disabled composer.
    if !can_view_channel(state, user, ChannelKind::Text, channel_id).await
        || !has_channel_permission(
            state,
            user,
            ChannelKind::Text,
            channel_id,
            crate::permissions::SEND_MESSAGES,
        )
        .await
    {
        send_error(sender, errors::SEND_PERMISSION_DENIED).await;
        return false;
    }

    if !security::check_message_rate_limit(&state.rate_limiter, user).await {
        send_error(sender, errors::MESSAGE_RATE_LIMIT).await;
        return false;
    }

    if super::moderation::is_muted(state, user).await {
        send_error(sender, errors::MUTED).await;
        return false;
    }

    true
}

/// Every field of a stored message that comes from the client's `chat`
/// frame, plus the `user` and `channelId` the server has just stamped.
/// `mentions` is not among them: `handle_chat` alone authorizes group pings
/// and puts them back, so a scheduled body can never carry one on the
/// strength of a permission that may be gone when it is posted.
const CLIENT_MESSAGE_FIELDS: [&str; 13] = [
    "type",
    "user",
    "channelId",
    "text",
    "image",
    "imageKey",
    "attachment",
    "spoiler",
    "tts",
    "poll",
    "enc",
    "replyTo",
    "expiresAt",
];

/// Turn a client `chat` frame into the body the server stores: the encryption
/// shape the channel demands, auto-moderation, the profanity mask, the stamped
/// author and channel, and the reply rebuilt from the message it quotes.
/// Returns the message's timestamp, or `Err(())` once the client has been told
/// why the frame was refused.
///
/// Everything here is *content* policy, which is why [`super::scheduled`]
/// applies it at compose time: the author is present to hear the refusal, and
/// a message that would be blocked should not sit in a queue for a week first.
/// The caller is still responsible for authorization —
/// [`authorize_send`] — and for anything about *when* the message is posted.
pub(super) async fn prepare_chat_body(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &mut Value,
    channel_id: i32,
    user: &str,
) -> Result<DateTime<Utc>, ()> {
    // An encrypted channel takes sealed envelopes and nothing else; a
    // plaintext one takes plaintext and no `enc`. Deciding this from the
    // channel's stored flag rather than from the frame is what keeps a client
    // from opting a message out of the channel's encryption.
    let max_length = super::chat_settings::max_message_length(state).await;
    let encrypted = channel_is_e2ee(state, channel_id).await;

    // A poll is refused outright in an encrypted channel rather than sealed:
    // the server counts the votes, so it would have to see them — and the
    // options too, to know what was voted for. The question is the message
    // text, so a poll without one is no poll.
    let mut poll = None;
    if let Some(raw) = v.get("poll").filter(|p| !p.is_null()) {
        if encrypted {
            send_error(sender, errors::CANNOT_POLL_ENCRYPTED).await;
            return Err(());
        }
        let has_question = v
            .get("text")
            .and_then(|t| t.as_str())
            .is_some_and(|t| !t.trim().is_empty());
        match parse_poll(raw) {
            Ok(parsed) if has_question => poll = Some(parsed),
            Ok(_) => {
                send_error(sender, errors::INVALID_POLL).await;
                return Err(());
            }
            Err(code) => {
                send_error(sender, code).await;
                return Err(());
            }
        }
    }

    if encrypted {
        if PLAINTEXT_MESSAGE_FIELDS
            .iter()
            .any(|field| v.get(field).is_some_and(|value| !value.is_null()))
        {
            send_error(sender, errors::CHANNEL_REQUIRES_ENCRYPTION).await;
            return Err(());
        }
        match sealed_message(v, max_length) {
            Ok(enc) => v["enc"] = enc,
            Err(code) => {
                send_error(sender, code).await;
                return Err(());
            }
        }
    } else {
        if let Some(text) = v.get("text").and_then(|t| t.as_str())
            && text.len() > max_length
        {
            send_error(sender, errors::MESSAGE_TOO_LONG).await;
            return Err(());
        }
        if let Some(map) = v.as_object_mut() {
            map.remove("enc");
        }
    }

    // Auto-moderation sees the text as it was typed, before the mask below:
    // a word the filter would star out must not be able to walk a rule that
    // matches it. Like the mask it is a no-op in an encrypted channel, where
    // there is no text to read.
    if !encrypted
        && let Some(text) = v.get("text").and_then(|t| t.as_str())
        && super::automod::screen(state, sender, user, text).await
            == super::automod::Screen::Blocked
    {
        return Err(());
    }

    // Masking happens before the message is stored or broadcast, so the
    // filtered form is the only one any other client can ever see. It is a
    // no-op in an encrypted channel: the server holds no text to mask there,
    // which is a limit of the profanity filter rather than a way around it.
    super::chat_settings::apply_profanity_filter(state, v).await;

    // A poll's options are words posted to the channel like the question, so
    // they clear the same rule screen and mask; otherwise the options would
    // be the place to put whatever the text may not say.
    if let Some(mut poll) = poll {
        if let Some(options) = poll["options"].as_array_mut() {
            let joined = options
                .iter()
                .filter_map(|o| o.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if super::automod::screen(state, sender, user, &joined).await
                == super::automod::Screen::Blocked
            {
                return Err(());
            }
            for option in options.iter_mut() {
                let masked =
                    super::chat_settings::mask_text(state, option.as_str().unwrap_or("")).await;
                *option = Value::String(masked);
            }
        }
        v["poll"] = poll;
    } else if let Some(map) = v.as_object_mut() {
        map.remove("poll");
    }

    v["user"] = Value::String(user.to_string());
    v["channelId"] = Value::from(channel_id);
    if let Some(map) = v.as_object_mut() {
        // Only the fields a client may write survive; everything else on a
        // stored message is stamped by the server. A denylist here let a
        // client claim `bot`, and before that `forwardedFrom`, which put
        // words under another member's name with the server's own
        // attribution chip on top (see `forwarded_body`).
        map.retain(|field, _| CLIENT_MESSAGE_FIELDS.contains(&field.as_str()));
    }
    let timestamp = stamp_message_time(v);

    // Replies carry only the target message id from the client; the quoted
    // snippet and thread root are rebuilt from the stored message so a client
    // cannot forge quotes or attach messages to arbitrary threads.
    let reply_target = v.get("replyTo").and_then(|r| match r {
        Value::Number(n) => n.as_i64(),
        Value::Object(o) => o.get("id").and_then(|i| i.as_i64()),
        _ => None,
    });
    if let Some(map) = v.as_object_mut() {
        map.remove("replyTo");
        map.remove("threadId");
    }
    if let Some(target_id) = reply_target {
        match db::get_message_record(&state.db, target_id).await {
            Ok(Some(record)) if record.channel_id == channel_id => {
                let quoted_user = record
                    .content
                    .get("user")
                    .and_then(|u| u.as_str())
                    .unwrap_or("");
                // The quoted snippet is rebuilt from the stored message so a
                // client cannot forge it. In an encrypted channel there is no
                // stored text to quote, so the snippet stays empty and the
                // sender's own copy of it travels inside the ciphertext
                // instead — forgeable only to the members who already hold the
                // key, which is the same set that can read both messages.
                let quoted_text = if encrypted {
                    String::new()
                } else {
                    reply_preview(
                        record
                            .content
                            .get("text")
                            .and_then(|t| t.as_str())
                            .unwrap_or(""),
                        MAX_REPLY_PREVIEW_CHARS,
                    )
                };
                v["replyTo"] = serde_json::json!({
                    "id": target_id,
                    "user": quoted_user,
                    "text": quoted_text,
                });
                // Replying to a reply joins the existing thread instead of
                // starting a nested one.
                let thread_root = record
                    .content
                    .get("threadId")
                    .and_then(|t| t.as_i64())
                    .unwrap_or(target_id);
                v["threadId"] = Value::from(thread_root);
            }
            Ok(_) => {
                send_error(sender, errors::REPLY_TARGET_NOT_FOUND).await;
                return Err(());
            }
            Err(error) => {
                error!("failed to load reply target {target_id}: {error}");
            }
        }
    }

    Ok(timestamp)
}

/// Handle chat message: persist, broadcast, and schedule ephemeral deletion.
#[tracing::instrument(skip(state, sender, v), fields(channel_id = %channel_id, user = ?user_name))]
pub(super) async fn handle_chat(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &mut Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    let user = match user_name {
        Some(u) => u,
        None => return,
    };

    if !authorize_send(state, sender, channel_id, user).await {
        return;
    }

    // Slow mode is checked before anything is written, and only recorded once
    // the message is actually on its way (in `publish_message`), so a rejected
    // message never costs the sender their turn.
    if !super::chat_settings::slow_mode_allows(state, user).await {
        send_error(sender, errors::SLOW_MODE).await;
        return;
    }

    let mentions = match group_mentions(state, v, user).await {
        Ok(mentions) => mentions,
        Err(code) => {
            send_error(sender, code).await;
            return;
        }
    };

    let Ok(timestamp) = prepare_chat_body(state, sender, v, channel_id, user).await else {
        return;
    };
    if let Some(mentions) = mentions {
        v["mentions"] = mentions;
    }

    let ephemeral_expiry = v
        .get("expiresAt")
        .and_then(|value| value.as_str())
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|parsed| {
            parsed.with_timezone(&Utc).clamp(
                timestamp + ChronoDuration::seconds(MIN_EPHEMERAL_SECONDS),
                timestamp + ChronoDuration::seconds(MAX_EPHEMERAL_SECONDS),
            )
        });
    match ephemeral_expiry {
        Some(expiry) => {
            v["expiresAt"] = Value::String(expiry.to_rfc3339());
            v["ephemeral"] = Value::Bool(true);
        }
        None => {
            if let Some(map) = v.as_object_mut() {
                map.remove("expiresAt");
            }
        }
    }

    publish_message(state, v, channel_id, user, &timestamp, ephemeral_expiry).await;
}

/// Store a finished message frame and announce it everywhere it has to be
/// announced: to the destination channel's own broadcast, and server-wide as
/// a `message-notify` so clients viewing another channel can still count it.
///
/// Shared by a new message and by a forwarded copy. Both are an ordinary
/// message by the time the frame is built, and both have to land on every one
/// of these steps — a copy that skipped the notify would simply never raise
/// anyone's unread badge.
pub(super) async fn publish_message(
    state: &Arc<AppState>,
    v: &mut Value,
    channel_id: i32,
    user: &str,
    timestamp: &DateTime<Utc>,
    ephemeral_expiry: Option<DateTime<Utc>>,
) {
    ensure_reactions(v);
    ensure_time(v, timestamp);

    let out = serde_json::to_string(&v).unwrap_or_else(|_| v.to_string());
    match db::insert_message(&state.db, channel_id, &out).await {
        Ok(id) => {
            v["id"] = Value::from(id);
            let out_with_id = serde_json::to_string(&v).unwrap_or_else(|_| out.clone());
            let chan_tx = get_or_create_channel(state, channel_id).await;
            let _ = chan_tx.send(out_with_id.into());

            // Channel broadcasts only reach clients joined to this channel, so
            // additionally announce the message globally. Clients use this to
            // track unread counts and mentions for channels they are not
            // currently viewing.
            // Carries the sealed envelope rather than the text for an
            // encrypted channel: the frame is already filtered to members (see
            // `Route::of`), and they hold the key, so
            // mention highlighting keeps working without the server ever
            // handling the plaintext.
            let mut notify = serde_json::json!({
                "type": "message-notify",
                "channelId": channel_id,
                "id": id,
                "user": user,
                "text": v.get("text").cloned().unwrap_or(Value::Null),
            });
            if let Some(enc) = v.get("enc") {
                notify["enc"] = enc.clone();
            }
            // Group pings matter most to exactly these clients: members who
            // are elsewhere and would otherwise not hear about the message.
            if let Some(mentions) = v.get("mentions") {
                notify["mentions"] = mentions.clone();
            }
            broadcast(state, &notify);

            if let Some(expiry) = ephemeral_expiry {
                schedule_ephemeral_deletion(Arc::clone(state), id, channel_id, expiry);
            }

            // Lifetime stats (no-op unless server and user both opted in).
            super::stats::record(state, user, super::stats::chat_message_deltas(v)).await;

            // Starts this sender's slow mode interval; a no-op while slow
            // mode is off.
            super::chat_settings::note_message_sent(state, user).await;
        }
        Err(e) => error!("db insert error: {e}"),
    }
}

/// Handle a request to forward an existing message into another text channel.
///
/// The client names a message id and a destination and nothing else: the words
/// *and* the attribution are both copied out of the row the server stored (see
/// [`forwarded_body`]). A client-composed "quote" would let anyone make any
/// member appear to have said anything, in front of a channel with no way to
/// check — the same reason a reply's snippet is rebuilt rather than trusted.
///
/// Forwarding into a direct message is not this frame. DM content is
/// end-to-end encrypted, so there is no copy for the server to make; the
/// client composes that one itself and the attribution travels sealed with it
/// (see `murmer_client/src/lib/chat/forward.ts`).
pub(super) async fn handle_forward_message(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(user) = user_name.clone() else {
        send_error(sender, errors::NOT_AUTHENTICATED).await;
        return;
    };

    let Some(message_id) = v.get("messageId").and_then(|m| m.as_i64()) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return;
    };
    let Some(target_id) = i32_field(v, "channelId") else {
        send_error(sender, errors::UNKNOWN_CHANNEL).await;
        return;
    };

    if !security::check_message_rate_limit(&state.rate_limiter, &user).await {
        send_error(sender, errors::MESSAGE_RATE_LIMIT).await;
        return;
    }
    if super::moderation::is_muted(state, &user).await {
        send_error(sender, errors::MUTED).await;
        return;
    }
    if !super::chat_settings::slow_mode_allows(state, &user).await {
        send_error(sender, errors::SLOW_MODE).await;
        return;
    }

    let mut out = match prepare_forward(state, &user, message_id, target_id).await {
        Ok(body) => body,
        Err(code) => {
            send_error(sender, code).await;
            return;
        }
    };

    // The stored copy passed the length limit when it was written, but the
    // limit may have been lowered since and the copy is a new message under
    // the current policy.
    let max_length = super::chat_settings::max_message_length(state).await;
    if out
        .get("text")
        .and_then(|t| t.as_str())
        .is_some_and(|text| text.len() > max_length)
    {
        send_error(sender, errors::MESSAGE_TOO_LONG).await;
        return;
    }

    out["type"] = Value::String("chat".to_string());
    out["user"] = Value::String(user.clone());
    out["channelId"] = Value::from(target_id);
    let timestamp = Utc::now();
    out["timestamp"] = Value::String(timestamp.to_rfc3339());

    // The copy answers to the current policy, not the one in force when the
    // original was written — otherwise forwarding an old message would be the
    // cheapest way to walk a rule or a word past both of them. The stored text
    // has already been masked once, so unlike `handle_chat` this cannot see it
    // exactly as it was typed; it screens what there is.
    if let Some(text) = out.get("text").and_then(|t| t.as_str())
        && super::automod::screen(state, sender, &user, text).await
            == super::automod::Screen::Blocked
    {
        return;
    }
    super::chat_settings::apply_profanity_filter(state, &mut out).await;

    publish_message(state, &mut out, target_id, &user, &timestamp, None).await;
}

pub(super) async fn handle_delete_message(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    let requester = match user_name.clone() {
        Some(name) => name,
        None => {
            send_error(sender, errors::NOT_AUTHENTICATED).await;
            return;
        }
    };

    let Some(message_id) = v.get("messageId").and_then(|m| m.as_i64()) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return;
    };

    let record = match db::get_message_record(&state.db, message_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
            return;
        }
        Err(error) => {
            error!("failed to load message {message_id} for deletion: {error}");
            send_error(sender, errors::MESSAGE_DELETE_FAILED).await;
            return;
        }
    };

    if record.channel_id != channel_id {
        send_error(sender, errors::MESSAGE_WRONG_CHANNEL).await;
        return;
    }

    let is_own = record.content.get("user").and_then(|u| u.as_str()) == Some(requester.as_str());
    let allowed = is_own
        || has_channel_permission(
            state,
            &requester,
            ChannelKind::Text,
            channel_id,
            crate::permissions::MANAGE_MESSAGES,
        )
        .await;

    if !allowed {
        send_error(sender, errors::MESSAGE_PERMISSION_DENIED).await;
        return;
    }

    match db::delete_message(&state.db, message_id).await {
        Ok(true) => {
            let payload = serde_json::json!({
                "type": "message-deleted",
                "id": message_id,
                "channelId": record.channel_id,
            });
            send_to_channel(state, record.channel_id, &payload).await;

            // Only deleting one's own message counts towards the stat;
            // moderator deletions say nothing about the requester's habits.
            if is_own {
                super::stats::record(state, &requester, vec![(db::Stat::MessagesDeleted, 1)]).await;

                // A sealed message hides which files it carries, so its
                // author's client names them (at most an image and an
                // attachment). Only the author's own uploads are released.
                let files: Vec<String> = v
                    .get("files")
                    .and_then(|f| f.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|k| k.as_str().map(str::to_owned))
                    .take(2)
                    .collect();
                if !files.is_empty()
                    && let Err(e) = db::release_own_uploads(&state.db, &requester, files).await
                {
                    error!("failed to release uploads of message {message_id}: {e}");
                }
            }
        }
        Ok(false) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
        }
        Err(error) => {
            error!("failed to delete message {message_id}: {error}");
            send_error(sender, errors::MESSAGE_DELETE_FAILED).await;
        }
    }
}

/// Handle `purge-channel-messages`: delete the newest `count` messages of the
/// connection's current channel. Needs `MANAGE_MESSAGES` there, exactly as
/// deleting one other member's message does.
pub(super) async fn handle_purge_channel_messages(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    let Some(requester) = user_name.as_deref() else {
        send_error(sender, errors::NOT_AUTHENTICATED).await;
        return;
    };
    let Some(count) = v
        .get("count")
        .and_then(|c| c.as_u64())
        .and_then(|c| usize::try_from(c).ok())
        .filter(|c| (1..=MAX_PURGE_COUNT).contains(c))
    else {
        send_error(sender, errors::INVALID_PURGE_COUNT).await;
        return;
    };
    if !has_channel_permission(
        state,
        requester,
        ChannelKind::Text,
        channel_id,
        crate::permissions::MANAGE_MESSAGES,
    )
    .await
    {
        send_error(sender, errors::MESSAGE_PERMISSION_DENIED).await;
        return;
    }

    let ids = match db::delete_latest_messages(&state.db, channel_id, count).await {
        Ok(ids) => ids,
        Err(error) => {
            error!("failed to purge channel {channel_id}: {error}");
            send_error(sender, errors::MESSAGE_DELETE_FAILED).await;
            return;
        }
    };
    if ids.is_empty() {
        return;
    }
    // Logged before the broadcast, so anyone who has seen the deletions can
    // already find them in the audit log.
    let channel = db::get_channel_by_id(&state.db, channel_id)
        .await
        .map_or_else(|| format!("channel {channel_id}"), |record| record.name);
    record_audit(
        state,
        crate::db::actions::PURGE_CHANNEL,
        requester,
        &channel,
        &format!("{} messages", ids.len()),
    )
    .await;
    // One `message-deleted` per id: the client already handles that frame,
    // and its cost is bounded by `MAX_PURGE_COUNT`.
    for id in &ids {
        let payload = serde_json::json!({
            "type": "message-deleted",
            "id": id,
            "channelId": channel_id,
        });
        send_to_channel(state, channel_id, &payload).await;
    }
}

/// Handle edit message request. Only the original author may edit a message.
pub(super) async fn handle_edit_message(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    let requester = match user_name.clone() {
        Some(name) => name,
        None => {
            send_error(sender, errors::NOT_AUTHENTICATED).await;
            return;
        }
    };

    let Some(message_id) = v.get("messageId").and_then(|m| m.as_i64()) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return;
    };

    // An edit puts new words in the channel, so it needs everything a new
    // message needs: a muted member, or one who lost Send or the channel
    // itself, must not keep talking through their old messages.
    if !authorize_send(state, sender, channel_id, &requester).await {
        return;
    }

    // An edit replaces the message's payload, so it has to arrive in whatever
    // form the channel stores: a sealed envelope in an encrypted channel, text
    // in a plaintext one.
    let encrypted = channel_is_e2ee(state, channel_id).await;
    let max_length = super::chat_settings::max_message_length(state).await;
    let mut new_enc = Value::Null;
    // The replacement text of a plaintext channel, neither screened nor
    // masked yet: screening can mute whoever sent it, so it waits until the
    // edit is known to be one this user is allowed to make at all.
    let mut raw_text = "";
    if encrypted {
        if v.get("text").is_some_and(|value| !value.is_null()) {
            send_error(sender, errors::CHANNEL_REQUIRES_ENCRYPTION).await;
            return;
        }
        match sealed_message(v, max_length) {
            Ok(enc) => new_enc = enc,
            Err(code) => {
                send_error(sender, code).await;
                return;
            }
        }
    } else {
        let Some(text) = v.get("text").and_then(|t| t.as_str()) else {
            send_error(sender, errors::INVALID_MESSAGE_TEXT).await;
            return;
        };
        if text.trim().is_empty() || text.len() > max_length {
            send_error(sender, errors::MESSAGE_TOO_LONG).await;
            return;
        }
        raw_text = text;
    }
    let record = match db::get_message_record(&state.db, message_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
            return;
        }
        Err(error) => {
            error!("failed to load message {message_id} for edit: {error}");
            send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
            return;
        }
    };

    if record.channel_id != channel_id {
        send_error(sender, errors::MESSAGE_WRONG_CHANNEL).await;
        return;
    }

    if let Err(code) = may_edit_message(&record.content, &requester) {
        send_error(sender, code).await;
        return;
    }

    // An edit runs through the same rules and the same filter as a new
    // message: otherwise posting and immediately editing would walk straight
    // past both. There is nothing to screen or filter in an encrypted
    // channel — the server never sees the text, before or after the edit.
    let mut new_text = String::new();
    if !encrypted {
        if super::automod::screen(state, sender, &requester, raw_text).await
            == super::automod::Screen::Blocked
        {
            return;
        }
        new_text = super::chat_settings::mask_text(state, raw_text).await;
    }

    let mut content = record.content.clone();
    let edited_at = Utc::now().to_rfc3339();
    if encrypted {
        content["enc"] = new_enc.clone();
        // A message from before the channel was encrypted must not keep its
        // old plaintext beside the sealed edit.
        if let Some(map) = content.as_object_mut() {
            map.remove("text");
        }
    } else {
        content["text"] = Value::String(new_text.clone());
    }
    content["edited"] = Value::Bool(true);
    content["editedAt"] = Value::String(edited_at.clone());

    let serialized = match serde_json::to_string(&content) {
        Ok(out) => out,
        Err(error) => {
            error!("failed to serialize edited message {message_id}: {error}");
            send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
            return;
        }
    };

    match db::update_message_content(&state.db, message_id, &serialized).await {
        Ok(true) => {
            let mut payload = serde_json::json!({
                "type": "message-edited",
                "id": message_id,
                "channelId": record.channel_id,
                "editedAt": edited_at,
            });
            if encrypted {
                payload["enc"] = new_enc;
            } else {
                payload["text"] = Value::String(new_text.clone());
            }
            send_to_channel(state, record.channel_id, &payload).await;

            super::stats::record(state, &requester, vec![(db::Stat::MessagesEdited, 1)]).await;
        }
        Ok(false) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
        }
        Err(error) => {
            error!("failed to edit message {message_id}: {error}");
            send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
        }
    }
}

/// Handle a thread load request: return the root message and all replies that
/// belong to its thread.
pub(super) async fn handle_load_thread(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    channel_id: i32,
    user_name: &Option<String>,
) {
    if !can_view_text(state, user_name, channel_id).await {
        return;
    }
    let root_id = match v.get("rootId").and_then(|r| r.as_i64()) {
        Some(id) => id,
        None => {
            send_error(sender, errors::INVALID_MESSAGE_ID).await;
            return;
        }
    };

    match db::fetch_thread(&state.db, channel_id, root_id, MAX_THREAD_MESSAGES).await {
        Ok(rows) => {
            let messages = db::hydrate_messages(&state.db, rows, channel_id).await;

            let payload = serde_json::json!({
                "type": "thread",
                "rootId": root_id,
                "channelId": channel_id,
                "messages": messages,
            });
            send_json(sender, &payload).await;
        }
        Err(error) => {
            error!("failed to load thread {root_id}: {error}");
            send_error(sender, errors::THREAD_LOAD_FAILED).await;
        }
    }
}

/// Handle a typing notification: rebroadcast it to everyone in the channel.
/// Typing events are transient and never persisted; a per-connection throttle
/// keeps a misbehaving client from flooding the channel.
pub(super) async fn handle_typing(
    state: &Arc<AppState>,
    channel_id: i32,
    user_name: &Option<String>,
    last_typing_broadcast: &mut Option<std::time::Instant>,
) {
    let Some(user) = user_name.as_deref() else {
        return;
    };

    let throttle = std::time::Duration::from_millis(TYPING_BROADCAST_INTERVAL_MS);
    if let Some(prev) = last_typing_broadcast
        && prev.elapsed() < throttle
    {
        return;
    }
    *last_typing_broadcast = Some(std::time::Instant::now());

    let payload = serde_json::json!({
        "type": "typing",
        "user": user,
        "channelId": channel_id,
    });
    send_to_channel(state, channel_id, &payload).await;
}

/// Handle a `poll-vote`: cast, change or (with a null `option`) take back
/// the sender's one vote on a poll, then send the poll's whole tally to its
/// channel. The rules live in [`prepare_poll_vote`].
pub(super) async fn handle_poll_vote(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(user) = user_name.as_deref() else {
        send_error(sender, errors::NOT_AUTHENTICATED).await;
        return;
    };
    let Some(message_id) = v.get("messageId").and_then(|m| m.as_i64()) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return;
    };
    let option = match v.get("option") {
        None | Some(Value::Null) => None,
        Some(raw) => match raw.as_u64().and_then(|o| usize::try_from(o).ok()) {
            Some(option) => Some(option),
            None => {
                send_error(sender, errors::INVALID_POLL).await;
                return;
            }
        },
    };

    let (channel_id, poll) = match prepare_poll_vote(state, user, message_id, option).await {
        Ok(found) => found,
        Err(code) => {
            send_error(sender, code).await;
            return;
        }
    };
    if let Err(e) = db::set_poll_vote(&state.db, message_id, user, option).await {
        error!("db poll vote error: {e}");
        send_error(sender, errors::POLL_VOTE_FAILED).await;
        return;
    }
    let votes = match db::get_poll_votes_for_messages(&state.db, &[message_id]).await {
        Ok(mut map) => map.remove(&message_id).unwrap_or_default(),
        Err(e) => {
            error!("db poll tally error: {e}");
            return;
        }
    };
    let payload = serde_json::json!({
        "type": "poll-update",
        "channelId": channel_id,
        "messageId": message_id,
        "votes": db::poll_tally(&poll, &votes),
    });
    send_to_channel(state, channel_id, &payload).await;
}

/// Handle reaction (add/remove emoji) request.
pub(super) async fn handle_react(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let user = match user_name.clone() {
        Some(name) => name,
        None => {
            send_error(sender, errors::NOT_AUTHENTICATED).await;
            return;
        }
    };

    let Some(message_id) = v.get("messageId").and_then(|m| m.as_i64()) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return;
    };

    let Some(action) = v.get("action").and_then(|a| a.as_str()) else {
        send_error(sender, errors::INVALID_REACTION_ACTION).await;
        return;
    };

    let Some(raw_emoji) = v.get("emoji").and_then(|e| e.as_str()) else {
        send_error(sender, errors::INVALID_EMOJI).await;
        return;
    };

    let emoji = raw_emoji.trim();
    if !is_valid_reaction_key(emoji) {
        send_error(sender, errors::INVALID_EMOJI).await;
        return;
    }

    // A mute silences reactions too; removing one stays possible.
    if action == "add" && super::moderation::is_muted(state, &user).await {
        send_error(sender, errors::MUTED).await;
        return;
    }

    // Adding a shortcode reaction requires the emoji to actually exist so
    // junk shortcodes cannot be planted; removal stays permissive so
    // reactions of since-deleted emojis remain removable.
    if action == "add" && is_emoji_shortcode(emoji) {
        match db::emoji_exists(&state.db, emoji.trim_matches(':')).await {
            Ok(true) => {}
            Ok(false) => {
                send_error(sender, errors::INVALID_EMOJI).await;
                return;
            }
            Err(e) => {
                error!("db emoji lookup error: {e}");
                send_error(sender, errors::REACTION_FAILED).await;
                return;
            }
        }
    }

    // The full record is loaded (not just the channel) so reaction stats can
    // credit the message author with a received reaction.
    let target_record = match db::get_message_record(&state.db, message_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
            return;
        }
        Err(e) => {
            error!("failed to lookup message for reaction: {e}");
            send_error(sender, errors::REACTION_FAILED).await;
            return;
        }
    };
    let target_channel_id = target_record.channel_id;

    // Reacting requires seeing the channel; adding a reaction additionally
    // requires SEND_MESSAGES there. Removing your own reaction stays allowed as
    // long as you can still see the channel.
    if !can_view_channel(state, &user, ChannelKind::Text, target_channel_id).await
        || (action == "add"
            && !has_channel_permission(
                state,
                &user,
                ChannelKind::Text,
                target_channel_id,
                crate::permissions::SEND_MESSAGES,
            )
            .await)
    {
        send_error(sender, errors::SEND_PERMISSION_DENIED).await;
        return;
    }

    let result = match action {
        "add" => db::add_reaction(&state.db, message_id, &user, emoji).await,
        "remove" => db::remove_reaction(&state.db, message_id, &user, emoji)
            .await
            .map(|()| true),
        _ => {
            send_error(sender, errors::INVALID_REACTION_ACTION).await;
            return;
        }
    };

    match result {
        Ok(true) => {}
        Ok(false) => {
            send_error(sender, errors::REACTION_LIMIT).await;
            return;
        }
        Err(e) => {
            error!("db reaction error: {e}");
            send_error(sender, errors::REACTION_FAILED).await;
            return;
        }
    }

    if action == "add" {
        // Lifetime totals only count additions; taking a reaction back does
        // not subtract. Both sides are gated by their own opt-in.
        let author = target_record.content.get("user").and_then(|u| u.as_str());
        super::stats::record_reaction_added(state, &user, author, emoji).await;
    }

    let reactions = match db::get_reaction_summary(&state.db, message_id).await {
        Ok(map) => map,
        Err(e) => {
            error!("db reaction summary error: {e}");
            return;
        }
    };

    let payload = serde_json::json!({
        "type": "reaction-update",
        "channelId": target_channel_id,
        "messageId": message_id,
        "reactions": reactions,
    });
    send_to_channel(state, target_channel_id, &payload).await;
}
