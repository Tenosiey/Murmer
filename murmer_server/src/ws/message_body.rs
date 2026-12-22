//! What a stored message consists of: reply snippets, forwards, polls and
//! sealed payloads, built or checked before anything reaches the database.
//!
//! A quote, a forward's attribution and a poll's options are always assembled
//! here from what the server stored or validated, never copied from a client
//! frame, because readers have no way of checking them.

use super::access::*;
use crate::channel_overrides::ChannelKind;
use crate::{AppState, db, permissions};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::sync::Arc;
use tracing::error;

/// Truncate quoted text for a reply snippet, respecting UTF-8 character
/// boundaries so multi-byte characters are never split.
pub fn reply_preview(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// The fields that hold a message's actual content.
///
/// A client may only send them in a *plaintext* channel. In an encrypted one
/// they are the plaintext the channel exists to keep off the server, so a
/// frame carrying any of them is rejected rather than quietly stripped: a
/// client that got this wrong has a bug its user needs to hear about, not a
/// message that silently loses its attachment.
///
/// `spoiler` belongs with them: it says the image is one, which is a fact
/// about the content, and a forward that dropped it would show the image
/// unblurred in the next channel.
///
/// They are also exactly what a forward copies — see [`forwarded_body`].
pub const PLAINTEXT_MESSAGE_FIELDS: [&str; 4] = ["text", "image", "attachment", "spoiler"];

/// Build the body of a forwarded message from the stored copy of its source.
///
/// Only the content fields travel: the rest of the stored frame belongs to
/// the original posting — its reactions, its thread, its edit marker, its
/// expiry — and would be false on the copy. In their place goes a
/// `forwardedFrom` stamp naming the original author and the channel the words
/// were written in.
///
/// The stamp is assembled here, from the row the server stored, for the same
/// reason [`reply_preview`] rebuilds a quote instead of trusting the sender's:
/// a forward puts words in somebody else's mouth in front of a whole channel,
/// and the readers have no way of checking them. A client that could name the
/// author itself could make any member appear to have said anything.
///
/// Forwarding a forward keeps the *original* stamp rather than nesting one
/// inside the other. The words are still the first author's, and a chain of
/// "forwarded from a forward of…" tells the reader nothing they wanted.
///
/// Returns `None` when the source holds nothing that can be copied.
pub fn forwarded_body(
    source_id: i64,
    source: &Value,
    source_channel_id: i32,
    source_channel_name: &str,
) -> Option<Value> {
    let mut body = Map::new();
    for field in PLAINTEXT_MESSAGE_FIELDS {
        if let Some(value) = source.get(field)
            && !value.is_null()
        {
            body.insert(field.to_string(), value.clone());
        }
    }
    if body.is_empty() {
        return None;
    }

    let attribution = source.get("forwardedFrom").cloned().unwrap_or_else(|| {
        serde_json::json!({
            "id": source_id,
            "user": source.get("user").and_then(|u| u.as_str()).unwrap_or(""),
            "channel": source_channel_name,
            "channelId": source_channel_id,
        })
    });
    body.insert("forwardedFrom".to_string(), attribution);
    Some(Value::Object(body))
}

/// Whether `requester` may rewrite the words of a stored message.
///
/// Two rules, and the second only exists because of the first. Editing
/// rewrites somebody's words, so unlike deletion it is never extended to
/// moderators — only the author may do it. A **forward** is the one message
/// whose author did not write it, so that rule stops protecting anyone there:
/// without the second check, forwarding a message and then editing it would
/// put arbitrary words under somebody else's name with the server's own
/// attribution still sitting on top of them. Deleting a forward stays
/// allowed — withdrawing it claims nothing.
pub fn may_edit_message(record: &Value, requester: &str) -> Result<(), &'static str> {
    if record.get("user").and_then(|user| user.as_str()) != Some(requester) {
        return Err(super::errors::MESSAGE_PERMISSION_DENIED);
    }
    if record
        .get("forwardedFrom")
        .is_some_and(|value| !value.is_null())
    {
        return Err(super::errors::CANNOT_EDIT_FORWARD);
    }
    Ok(())
}

/// Decide whether `user` may forward message `message_id` into text channel
/// `target_id`, and build the copy if they may.
///
/// Every rule specific to forwarding lives here rather than in the handler, so
/// the refusals are reachable from a test: they are the part of the feature
/// that has to hold. Returns the error frame to send back
/// ([`crate::ws::errors`]) or the message body to post.
///
/// The generic message rules — rate limit, mute, slow mode, the length cap —
/// are the caller's, because a forward answers to them exactly as a typed
/// message does.
pub async fn prepare_forward(
    state: &Arc<AppState>,
    user: &str,
    message_id: i64,
    target_id: i32,
) -> Result<Value, &'static str> {
    // The destination is gated exactly as a new message there would be: the
    // forward writes into that channel, so it answers to that channel's rules
    // and not to the one the connection happens to be sitting in.
    if !can_view_channel(state, user, ChannelKind::Text, target_id).await
        || !has_channel_permission(
            state,
            user,
            ChannelKind::Text,
            target_id,
            permissions::SEND_MESSAGES,
        )
        .await
    {
        return Err(super::errors::SEND_PERMISSION_DENIED);
    }

    let record = match db::get_message_record(&state.db, message_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return Err(super::errors::FORWARD_SOURCE_NOT_FOUND),
        Err(error) => {
            error!("failed to load forward source {message_id}: {error}");
            return Err(super::errors::FORWARD_SOURCE_NOT_FOUND);
        }
    };

    // Without this check forwarding would be a read oracle over every private
    // channel on the server: message ids are small integers, so guess one,
    // forward it somewhere you can post, and read what comes out. The answer
    // is deliberately the same code as "no such message", so guessing cannot
    // even tell a hidden message from a missing one.
    if !can_view_channel(state, user, ChannelKind::Text, record.channel_id).await {
        return Err(super::errors::FORWARD_SOURCE_NOT_FOUND);
    }

    // Either end being end-to-end encrypted stops the copy here. The server
    // holds no plaintext of a sealed message and no key to seal one with, so
    // the only way across that boundary would be to let the *client* supply
    // the words under a server-stamped attribution — the forgery this whole
    // frame exists to avoid.
    if channel_is_e2ee(state, record.channel_id).await || channel_is_e2ee(state, target_id).await {
        return Err(super::errors::CANNOT_FORWARD_ENCRYPTED);
    }

    // An ephemeral message was posted on the promise that it disappears. A
    // copy without that expiry breaks the promise, and a copy carrying it
    // would start a second countdown nobody asked for.
    if record.content.get("ephemeral") == Some(&Value::Bool(true)) {
        return Err(super::errors::CANNOT_FORWARD_EPHEMERAL);
    }

    // A poll's options and votes stay with the original: a copy would open a
    // second, empty tally under the forwarder's name with the original
    // author's attribution on top, and copying only the question would drop
    // what made it a poll.
    if record
        .content
        .get("poll")
        .is_some_and(|poll| !poll.is_null())
    {
        return Err(super::errors::CANNOT_FORWARD_POLL);
    }

    let source_channel_name = db::get_channel_by_id(&state.db, record.channel_id)
        .await
        .map(|channel| channel.name)
        .unwrap_or_default();
    forwarded_body(
        message_id,
        &record.content,
        record.channel_id,
        &source_channel_name,
    )
    .ok_or(super::errors::NOTHING_TO_FORWARD)
}

/// Why an end-to-end encrypted payload's fields were rejected.
#[derive(Debug, PartialEq, Eq)]
pub enum SealedPayloadError {
    /// Nonce or ciphertext is not valid base64, has the wrong nonce length,
    /// or the ciphertext is too short to contain the authenticator.
    Malformed,
    /// Decoded ciphertext exceeds the plaintext limit plus box overhead.
    TooLong,
}

/// Validate the encryption fields of an end-to-end encrypted payload (a direct
/// message, or a message in an encrypted channel). The server never sees the
/// plaintext, so this shape check — base64, exact nonce length, bounded
/// ciphertext size — is the only content validation possible before storing
/// the frame verbatim. `max_plaintext` is the plaintext budget the ciphertext
/// is allowed to cover, in bytes.
pub fn validate_sealed_payload(
    nonce_b64: &str,
    ciphertext_b64: &str,
    max_plaintext: usize,
) -> Result<(), SealedPayloadError> {
    use base64::{Engine as _, engine::general_purpose};

    let nonce = general_purpose::STANDARD
        .decode(nonce_b64)
        .map_err(|_| SealedPayloadError::Malformed)?;
    if nonce.len() != super::constants::BOX_NONCE_BYTES {
        return Err(SealedPayloadError::Malformed);
    }

    let ciphertext = general_purpose::STANDARD
        .decode(ciphertext_b64)
        .map_err(|_| SealedPayloadError::Malformed)?;
    // The authenticator alone (empty plaintext) is also rejected: clients
    // never send empty messages.
    if ciphertext.len() <= super::constants::BOX_OVERHEAD_BYTES {
        return Err(SealedPayloadError::Malformed);
    }
    if ciphertext.len() > max_plaintext + super::constants::BOX_OVERHEAD_BYTES {
        return Err(SealedPayloadError::TooLong);
    }
    Ok(())
}

/// Ensure reactions field exists and is a valid empty object if missing.
pub fn ensure_reactions(value: &mut Value) {
    if value.get("reactions").is_none() {
        value["reactions"] = Value::Object(Map::new());
    }
}

/// Ensure time field exists if missing, using the provided timestamp.
pub fn ensure_time(value: &mut Value, timestamp: &DateTime<Utc>) {
    if value.get("time").and_then(|t| t.as_str()).is_none() {
        value["time"] = Value::String(timestamp.format("%H:%M:%S").to_string());
    }
}

/// Validate the `poll` field of a client `chat` frame and rebuild it from its
/// known parts: the trimmed option labels and nothing else, so a client cannot
/// store a `votes` tally of its own making.
///
/// The question is the message's `text`, which is why it is not checked
/// here: it already answers to the length limit, auto-moderation and the
/// profanity filter like any other message.
pub fn parse_poll(raw: &Value) -> Result<Value, &'static str> {
    use super::constants::{MAX_POLL_OPTION_LENGTH, MAX_POLL_OPTIONS};
    let options = raw
        .get("options")
        .and_then(Value::as_array)
        .ok_or(super::errors::INVALID_POLL)?;
    if !(2..=MAX_POLL_OPTIONS).contains(&options.len()) {
        return Err(super::errors::INVALID_POLL);
    }
    let mut labels = Vec::with_capacity(options.len());
    for option in options {
        let label = option
            .as_str()
            .map(str::trim)
            .ok_or(super::errors::INVALID_POLL)?;
        if label.is_empty() || label.chars().count() > MAX_POLL_OPTION_LENGTH {
            return Err(super::errors::INVALID_POLL);
        }
        labels.push(label);
    }
    Ok(serde_json::json!({ "options": labels }))
}

/// Decide whether `user` may cast (`Some(option)`) or take back (`None`) a
/// vote on poll message `message_id`. Returns the poll's channel and its
/// stored `poll` field, or the error frame to send back.
///
/// Voting answers to the same rules as reacting: seeing the channel, and
/// for a new vote `SEND_MESSAGES` there and no mute; taking a vote back only
/// needs the channel to be visible. A message in a channel the voter cannot see is
/// reported as missing, so ids cannot be probed through this frame.
///
/// An encrypted channel refuses votes even on a poll posted before the
/// channel was switched to encryption: the server would go on learning who
/// chose what in a channel whose members were promised it learns nothing.
pub async fn prepare_poll_vote(
    state: &Arc<AppState>,
    user: &str,
    message_id: i64,
    option: Option<usize>,
) -> Result<(i32, Value), &'static str> {
    let record = match db::get_message_record(&state.db, message_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return Err(super::errors::MESSAGE_NOT_FOUND),
        Err(error) => {
            error!("failed to load poll {message_id}: {error}");
            return Err(super::errors::POLL_VOTE_FAILED);
        }
    };
    if !can_view_channel(state, user, ChannelKind::Text, record.channel_id).await {
        return Err(super::errors::MESSAGE_NOT_FOUND);
    }
    let Some(poll) = record.content.get("poll").filter(|p| p.is_object()) else {
        return Err(super::errors::INVALID_POLL);
    };
    if channel_is_e2ee(state, record.channel_id).await {
        return Err(super::errors::CANNOT_POLL_ENCRYPTED);
    }
    if let Some(option) = option {
        // A mute silences every way of speaking in a channel, a vote
        // included; taking one back stays possible.
        if super::handlers::is_muted(state, user).await {
            return Err(super::errors::MUTED);
        }
        if !has_channel_permission(
            state,
            user,
            ChannelKind::Text,
            record.channel_id,
            permissions::SEND_MESSAGES,
        )
        .await
        {
            return Err(super::errors::SEND_PERMISSION_DENIED);
        }
        let count = poll
            .get("options")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if option >= count {
            return Err(super::errors::INVALID_POLL);
        }
    }
    Ok((record.channel_id, poll.clone()))
}
