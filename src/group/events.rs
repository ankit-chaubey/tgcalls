use ntgcalls::{MediaState, StreamDevice, StreamType};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Joining,
    Joined,
    Leaving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantAction {
    Joined,
    Left,
    Updated,
}

/// Everything a client might want to react to about this call, beyond the
/// return values of `Call`'s own methods.
#[derive(Debug, Clone)]
pub enum GroupEvent {
    /// A stream (or a recording target) reached EOF.
    StreamEnded(StreamType, StreamDevice),
    /// A participant joined, left, or changed state (mute, video, etc).
    ParticipantUpdate {
        user_id: i64,
        action: ParticipantAction,
        is_self: bool,
    },
    /// You were removed from (or otherwise left) the call without calling
    /// `leave()` yourself. `Call`'s state is already reset to `Idle` by
    /// the time this fires.
    Left,
    /// The voice chat was ended for everyone.
    Ended,
    /// Your own mute / pause / camera / screen state changed, whether from
    /// a method on this `Call` or from the stream itself. Already pushed to
    /// Telegram by the time this fires.
    MediaStateChanged(MediaState),
    /// A text message was posted in the call's live chat. Messages you send
    /// yourself with [`crate::Call::send_message`] come back here too, with
    /// `is_self: true`.
    Message {
        /// Telegram's id for the message, unique within the call.
        id: i32,
        /// Sender, when it is a user (not a channel or chat posting as itself).
        from_user_id: Option<i64>,
        /// Unix timestamp.
        date: i32,
        text: String,
        from_admin: bool,
    },
}

pub(super) type EventHandler = Arc<dyn Fn(GroupEvent) + Send + Sync>;
