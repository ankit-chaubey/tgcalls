//! Telegram's E2E-encrypted "conference call", a genuinely different join/signaling flow from the classic group call in [`crate::Call`].

mod actor;
mod blocks;
mod chain;
mod controls;
mod engine;
mod events;
mod handle;
mod info;
mod join;
mod lifecycle;
mod manager;
mod media;
mod messages;
mod streams;
mod target;

use crate::error::TgCallsError;
use ntgcalls::MediaDescription;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

use actor::*;
use chain::*;
use engine::Actor;
pub use events::*;
use join::*;
pub use manager::*;
pub use target::*;

type Reply<T> = oneshot::Sender<Result<T, TgCallsError>>;

type ConnectSlot = Arc<Mutex<Option<oneshot::Sender<Result<(), ntgcalls::Error>>>>>;

/// One chat's E2E conference call, running on its own dedicated thread.
pub struct ConferenceCall {
    tx: mpsc::UnboundedSender<Command>,
    chat_id: i64,
    media: Arc<Mutex<MediaDescription>>,
}
