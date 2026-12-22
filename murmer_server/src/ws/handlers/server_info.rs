//! The answers behind the dashboard's server tabs: the running version, the
//! operator counters, and the connection quality members report about
//! themselves.
//!
//! Each is gated on its own permission and a refusal is dropped silently.
//! Clients ask on their own, on a timer or from a possibly stale view of
//! their role, so an error frame would surface as a toast nobody caused.

use crate::AppState;
use crate::ws::{access::has_permission, constants::MAX_REPORTED_STAT_MS, helpers::send_json};
use axum::extract::ws::{Message, WebSocket};
use futures::stream::SplitSink;
use serde_json::Value;
use std::sync::Arc;
use tracing::info;

/// Handle a request for server details (currently the running version).
/// Only answered for holders of `VIEW_SERVER_INFO`; the check
/// runs against the server-side role map, so clients cannot spoof access.
/// Unauthorised requests are dropped without an error frame: clients send
/// this automatically based on their (possibly stale) view of their own
/// role, so a denial must not surface as a user-facing error.
pub(super) async fn handle_get_server_info(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    user_name: &Option<String>,
) {
    let Some(requester) = user_name.as_deref() else {
        return;
    };

    if !has_permission(state, requester, crate::permissions::VIEW_SERVER_INFO).await {
        info!(requester, "Denied server info request");
        return;
    }

    let msg = serde_json::json!({
        "type": "server-info",
        "version": env!("CARGO_PKG_VERSION"),
    });
    send_json(sender, &msg).await;
}

/// Handle `get-server-metrics`: answer with the live operator counters —
/// connections, frames taken in, database latency and rate-limit rejections.
///
/// Gated on `MANAGE_SERVER` like the storage report, and dropped silently
/// rather than answered with an error for the same reason as
/// `get-server-info`: the dashboard polls this on a timer, so a denial would
/// otherwise become a stream of error toasts.
///
/// The counters are cumulative and the frame carries the uptime with them, so
/// a viewer can turn two samples into the rate over its own polling interval
/// without the server keeping a window per viewer. See
/// [`crate::metrics`].
pub(super) async fn handle_get_server_metrics(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    user_name: &Option<String>,
) {
    let Some(requester) = user_name.as_deref() else {
        return;
    };

    if !has_permission(state, requester, crate::permissions::MANAGE_SERVER).await {
        info!(requester, "Denied server metrics request");
        return;
    }

    let m = crate::metrics::snapshot();
    let msg = serde_json::json!({
        "type": "server-metrics",
        "uptimeSeconds": m.uptime_secs,
        "connections": m.connections,
        "peakConnections": m.peak_connections,
        "frames": m.frames,
        "dbCalls": m.db_calls,
        "dbTotalMs": m.db_total_ms,
        "dbMaxMs": m.db_max_ms,
        "rejectedMessages": m.rejected_messages,
        "rejectedAuth": m.rejected_auth,
        "rejectedUploads": m.rejected_uploads,
        "rejectedFrames": m.rejected_frames,
        "rejectedPreviews": m.rejected_previews,
    });
    send_json(sender, &msg).await;
}

/// Store a client's self-reported connection quality numbers (ping, voice
/// RTT/jitter/packet loss). The entry is keyed by the authenticated user name
/// so clients cannot report on behalf of someone else, values are validated
/// and clamped, and everything stays in memory only (dropped on disconnect).
pub(super) async fn handle_connection_stats(
    state: &Arc<AppState>,
    v: &Value,
    user_name: &Option<String>,
) {
    let Some(user) = user_name.as_deref() else {
        return;
    };

    fn stat(v: &Value, key: &str, max: f64) -> Option<f64> {
        v.get(key)?
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| n.min(max))
    }

    let entry = crate::ConnectionStatsEntry {
        ping_ms: stat(v, "ping", MAX_REPORTED_STAT_MS),
        voice_rtt_ms: stat(v, "voiceRtt", MAX_REPORTED_STAT_MS),
        voice_jitter_ms: stat(v, "voiceJitter", MAX_REPORTED_STAT_MS),
        voice_loss_percent: stat(v, "voiceLoss", 100.0),
        updated_at: std::time::Instant::now(),
    };
    state
        .connection_stats
        .lock()
        .await
        .insert(user.to_string(), entry);
}

/// Send every user's latest self-reported connection stats to the requester.
/// Only answered for holders of `VIEW_CONNECTION_STATS`, checked against the server-side role
/// map so clients cannot spoof access. Unauthorised requests are dropped
/// silently, mirroring `get-server-info`.
pub(super) async fn handle_get_connection_stats(
    state: &Arc<AppState>,
    sender: &mut SplitSink<WebSocket, Message>,
    user_name: &Option<String>,
) {
    let Some(requester) = user_name.as_deref() else {
        return;
    };

    if !has_permission(state, requester, crate::permissions::VIEW_CONNECTION_STATS).await {
        info!(requester, "Denied connection stats request");
        return;
    }

    let stats: serde_json::Map<String, Value> = {
        let map = state.connection_stats.lock().await;
        map.iter()
            .map(|(user, entry)| {
                (
                    user.clone(),
                    serde_json::json!({
                        "ping": entry.ping_ms,
                        "voiceRtt": entry.voice_rtt_ms,
                        "voiceJitter": entry.voice_jitter_ms,
                        "voiceLoss": entry.voice_loss_percent,
                        "ageSeconds": entry.updated_at.elapsed().as_secs(),
                    }),
                )
            })
            .collect()
    };
    let msg = serde_json::json!({
        "type": "connection-stats-list",
        "stats": stats,
    });
    send_json(sender, &msg).await;
}
