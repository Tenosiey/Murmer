//! The WebSocket endpoint: dispatch in `handlers`, every authorization
//! decision in `access`, the shape of a stored message in `message_body`, and
//! the shared broadcast and routing helpers in `helpers`.

pub mod access;
pub mod constants;
pub mod errors;
mod handlers;
pub(crate) use handlers::cleanup_channel;
pub mod helpers;
pub mod message_body;
pub mod validation;

pub use handlers::{
    broadcast_pins, recover_claimed_scheduled_messages, spawn_message_retention, spawn_scheduler,
    ws_handler,
};
