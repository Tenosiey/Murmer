//! Direct message handlers: private chat between two users.
//!
//! Direct messages are end-to-end encrypted: clients encrypt with NaCl box
//! (X25519 keys derived from both users' Ed25519 identity keys), so the
//! server only ever validates, stores and relays `nonce`/`ciphertext` pairs
//! and never sees plaintext. Clients fetch a peer's public key with the
//! `get-user-key` frame, answered from the persistent name→key binding.
//! A DM sealed to the peer's post-quantum keys carries `v: 2`, which the
//! server keeps with it so clients know how to open it; see `sealed_dm`.
//!
//! DM frames travel over the global broadcast channel like presence updates,
//! but the socket loop only forwards a frame to its two participants (see
//! [`crate::Route::Dm`]), so other clients never receive the
//! content over the wire. Edits and deletions (`edit-dm`, `delete-dm`) are
//! the sender's alone and travel the same way, as `dm-edited` and
//! `dm-deleted` carrying both names. An edit is a fresh sealed payload; a
//! delete removes the stored ciphertext, which is both sides' copy.

use crate::ws::{constants::*, errors, helpers::*, message_body::*, validation::history_limit};
use crate::{AppState, db, security};
use axum::extract::ws::{Message, WebSocket};
use futures::stream::SplitSink;
use serde_json::Value;
use std::sync::Arc;
use tracing::error;

/// Handle an outgoing direct message: validate, persist and broadcast it to
/// the sender and recipient.
pub(super) async fn handle_dm(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(from) = user_name.clone() else {
        return;
    };

    if !security::check_message_rate_limit(&state.rate_limiter, &from).await {
        send_error(sender, errors::MESSAGE_RATE_LIMIT).await;
        return;
    }

    if super::moderation::is_muted(state, &from).await {
        send_error(sender, errors::MUTED).await;
        return;
    }

    let to = match v.get("to").and_then(|t| t.as_str()).map(str::trim) {
        Some(to) if !to.is_empty() => to.to_string(),
        _ => {
            send_error(sender, errors::DM_TARGET_NOT_FOUND).await;
            return;
        }
    };
    if to == from {
        send_error(sender, errors::CANNOT_DM_SELF).await;
        return;
    }
    if !state.known_users.lock().await.contains(&to) {
        send_error(sender, errors::DM_TARGET_NOT_FOUND).await;
        return;
    }

    let Some((nonce, ciphertext, layered)) = sealed_dm(sender, v).await else {
        return;
    };

    // The outgoing frame is rebuilt from known fields only, so a client
    // cannot smuggle extra (e.g. plaintext) fields into storage.
    let mut out = serde_json::json!({
        "type": "dm",
        "from": from,
        "to": to,
        "nonce": nonce,
        "ciphertext": ciphertext,
    });
    if layered {
        out["v"] = Value::from(2);
    }
    let timestamp = stamp_message_time(&mut out);
    ensure_time(&mut out, &timestamp);

    let content = out.to_string();
    match db::insert_direct_message(&state.db, &from, &to, &content).await {
        Ok(id) => {
            out["id"] = Value::from(id);
            // Delivered via the global broadcast; the socket loop filters the
            // frame so only the two participants receive it.
            broadcast(state, &out);

            // Only the count is recorded — DM content and recipients stay
            // out of the stats tables entirely.
            super::stats::record(state, &from, vec![(crate::db::Stat::DmsSent, 1)]).await;
        }
        Err(e) => {
            error!("Failed to persist direct message from {from} to {to}: {e}");
            send_error(sender, errors::DM_SEND_FAILED).await;
        }
    }
}

/// Load the DM a frame's `id` names, for its sender only. Anyone else is
/// told it does not exist — the recipient may know it does, but a third
/// party must not learn even that.
async fn own_dm(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user: &str,
) -> Option<(i64, String, Value)> {
    let Some(id) = v.get("id").and_then(Value::as_i64) else {
        send_error(sender, errors::INVALID_MESSAGE_ID).await;
        return None;
    };
    let (from, to, content) = match db::get_direct_message(&state.db, id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            send_error(sender, errors::MESSAGE_NOT_FOUND).await;
            return None;
        }
        Err(e) => {
            error!("Failed to load direct message {id}: {e}");
            send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
            return None;
        }
    };
    if from != user {
        let code = if to == user {
            errors::MESSAGE_PERMISSION_DENIED
        } else {
            errors::MESSAGE_NOT_FOUND
        };
        send_error(sender, code).await;
        return None;
    }
    let Ok(content) = serde_json::from_str::<Value>(&content) else {
        send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
        return None;
    };
    Some((id, to, content))
}

/// Handle `edit-dm`: replace the sealed payload of one of the sender's own
/// DMs with a new one.
pub(super) async fn handle_edit_dm(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(from) = user_name.clone() else {
        return;
    };
    if !security::check_message_rate_limit(&state.rate_limiter, &from).await {
        send_error(sender, errors::MESSAGE_RATE_LIMIT).await;
        return;
    }
    if super::moderation::is_muted(state, &from).await {
        send_error(sender, errors::MUTED).await;
        return;
    }
    // Shape-checked before anything is loaded, exactly as a new DM is.
    let Some((nonce, ciphertext, layered)) = sealed_dm(sender, v).await else {
        return;
    };
    let Some((id, to, mut content)) = own_dm(state, sender, v, &from).await else {
        return;
    };

    let edited_at = chrono::Utc::now().to_rfc3339();
    content["nonce"] = Value::from(nonce);
    content["ciphertext"] = Value::from(ciphertext);
    if layered {
        content["v"] = Value::from(2);
    } else if let Some(fields) = content.as_object_mut() {
        fields.remove("v");
    }
    content["edited"] = Value::Bool(true);
    content["editedAt"] = Value::from(edited_at.clone());
    match db::update_direct_message(&state.db, id, &content.to_string()).await {
        Ok(true) => {
            let mut out = serde_json::json!({
                "type": "dm-edited",
                "id": id,
                "from": from,
                "to": to,
                "nonce": nonce,
                "ciphertext": ciphertext,
                "editedAt": edited_at,
            });
            if layered {
                out["v"] = Value::from(2);
            }
            broadcast(state, &out);
        }
        Ok(false) => send_error(sender, errors::MESSAGE_NOT_FOUND).await,
        Err(e) => {
            error!("Failed to edit direct message {id}: {e}");
            send_error(sender, errors::MESSAGE_EDIT_FAILED).await;
        }
    }
}

/// Handle `delete-dm`: remove one of the sender's own DMs for both sides.
pub(super) async fn handle_delete_dm(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(from) = user_name.clone() else {
        return;
    };
    let Some((id, to, _)) = own_dm(state, sender, v, &from).await else {
        return;
    };
    match db::delete_direct_message(&state.db, id).await {
        Ok(true) => {
            let out = serde_json::json!({
                "type": "dm-deleted",
                "id": id,
                "from": from,
                "to": to,
            });
            broadcast(state, &out);
        }
        Ok(false) => send_error(sender, errors::MESSAGE_NOT_FOUND).await,
        Err(e) => {
            error!("Failed to delete direct message {id}: {e}");
            send_error(sender, errors::MESSAGE_DELETE_FAILED).await;
        }
    }
}

/// Handle a request for the conversation history with another user.
pub(super) async fn handle_load_dm_history(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(user) = user_name.clone() else {
        return;
    };
    let peer = match v.get("with").and_then(|w| w.as_str()).map(str::trim) {
        Some(peer) if !peer.is_empty() => peer.to_string(),
        _ => {
            send_error(sender, errors::DM_TARGET_NOT_FOUND).await;
            return;
        }
    };

    let before = v.get("before").and_then(|b| b.as_i64());
    let limit = history_limit(v.get("limit").and_then(|l| l.as_i64()));

    match db::fetch_dm_history(&state.db, &user, &peer, before, limit).await {
        Ok(rows) => {
            let mut msgs = Vec::new();
            for (id, content) in rows.into_iter().rev() {
                if let Ok(mut val) = serde_json::from_str::<Value>(&content) {
                    val["id"] = Value::from(id);
                    msgs.push(val);
                }
            }
            let payload = serde_json::json!({
                "type": "dm-history",
                "with": peer,
                "messages": msgs,
            });
            send_json(sender, &payload).await;
        }
        Err(e) => {
            error!("Failed to load DM history between {user} and {peer}: {e}");
            send_error(sender, errors::DM_HISTORY_FAILED).await;
        }
    }
}

/// Shape-check the sealed part of a `dm` or `edit-dm` frame. Returns the
/// nonce, the ciphertext and whether it is layered (`v: 2`, see
/// `dm-crypto.ts`), or sends the matching error. A layered DM carries two
/// X-Wing ciphertexts and the wraps of its message key besides the text, so
/// it is allowed that much more; any other `v` is refused rather than stored
/// as something no client can open.
async fn sealed_dm<'a>(
    sender: &mut SplitSink<WebSocket, Message>,
    v: &'a Value,
) -> Option<(&'a str, &'a str, bool)> {
    let layered = match v.get("v") {
        None => false,
        Some(version) if version.as_u64() == Some(2) => true,
        Some(_) => {
            send_error(sender, errors::INVALID_DM_PAYLOAD).await;
            return None;
        }
    };
    let (Some(nonce), Some(ciphertext)) = (
        v.get("nonce").and_then(|n| n.as_str()),
        v.get("ciphertext").and_then(|c| c.as_str()),
    ) else {
        send_error(sender, errors::INVALID_DM_PAYLOAD).await;
        return None;
    };
    let limit = if layered {
        MAX_MESSAGE_LENGTH + LAYERED_DM_OVERHEAD_BYTES
    } else {
        MAX_MESSAGE_LENGTH
    };
    match validate_sealed_payload(nonce, ciphertext, limit) {
        Ok(()) => Some((nonce, ciphertext, layered)),
        Err(SealedPayloadError::TooLong) => {
            send_error(sender, errors::MESSAGE_TOO_LONG).await;
            None
        }
        Err(SealedPayloadError::Malformed) => {
            send_error(sender, errors::INVALID_DM_PAYLOAD).await;
            None
        }
    }
}

/// Handle a request for the public key bound to a user name, which clients
/// need to encrypt direct messages for that user. Answered from the
/// persistent first-connection binding; `publicKey` is `null` when the name
/// has no binding (e.g. bots), meaning the user cannot receive encrypted DMs.
/// `pqKeys` is the post-quantum bundle the user published, or `null`.
pub(super) async fn handle_get_user_key(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    v: &Value,
) {
    let user = match v.get("user").and_then(|u| u.as_str()).map(str::trim) {
        Some(user) if !user.is_empty() => user.to_string(),
        _ => return,
    };
    let key = lookup_user_key(state, &user).await;
    // The bundle travels as the object the client signed; clients verify it
    // against `publicKey` before using it (`verifyPqKeys`).
    let pq_keys = match db::get_user_pq_keys(&state.db, &user).await {
        Ok(bundle) => bundle.and_then(|b| serde_json::from_str::<Value>(&b).ok()),
        Err(e) => {
            error!("Failed to look up post-quantum keys for {user}: {e}");
            None
        }
    };
    let msg = serde_json::json!({
        "type": "user-key",
        "user": user,
        "publicKey": key,
        "pqKeys": pq_keys,
    });
    send_json(sender, &msg).await;
}
