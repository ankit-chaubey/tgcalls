//! Telegram's E2E-encrypted "conference call" - a genuinely different
//! join/signaling flow from the classic group call in [`crate::Call`].
//! Membership and the shared encryption key live in a signed, append-only
//! block chain that clients build and verify themselves
//! (`ntgcalls::e2e::Session` on the native side); the server just relays
//! opaque blocks between participants instead of broadcasting a
//! participant list.
//!
//! # Why this is its own actor, not just another `Call` method
//!
//! `ntgcalls::NTgCalls` is `Send` but deliberately not `Sync` (see
//! the top of [`crate::Calls`]). That's fine for a plain stream-end
//! notification - forward it and move on. It's trickier here: answering
//! `on_subchain_request` means doing a `phone.*` RPC and then calling back
//! into `ntg.apply_blocks(...)` and `ntg.finish_subchain_request(...)`, and
//! answering `on_request_participants` means an RPC followed by
//! `ntg.update_audio_ssrc_mappings(...)`. A plain `tokio::spawn`ed task
//! can't hold a live `&NTgCalls` across an await, since `NTgCalls: !Sync`.
//!
//! So [`crate::ConferenceCall`] runs its own dedicated thread with its own
//! current-thread runtime, the same way the `Calls` worker does. Every
//! raw ntgcalls callback (`on_outbound_block`, `on_subchain_request`,
//! `on_request_participants`, `on_update_emojis`, `on_stream_end`) just
//! pushes a [`Command`] onto that actor's channel - no awaiting, no ntg
//! calls, no user code, so it's safe to call from ntgcalls' native WebRTC
//! thread. The receive loop is the one place that owns `ntg` and has a
//! real Tokio context, so it's the only place doing the actual
//! RPC-then-ntg-call work, one step at a time.

mod actor;
mod blocks;
mod chain;
mod controls;
mod engine;
mod events;
mod info;
mod join;
mod lifecycle;
mod manager;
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
/// See the module docs for why.
pub struct ConferenceCall {
    tx: mpsc::UnboundedSender<Command>,
    chat_id: i64,
    /// Mirror of what the actor is capturing, so `current_media` doesn't
    /// need a round trip to the actor thread.
    media: Arc<Mutex<MediaDescription>>,
}
