use ntgcalls::{Frame, MediaState, RemoteSource, StreamDevice, StreamMode, StreamType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConferenceState {
    Idle,
    Joining,
    Joined,
    Leaving,
}

/// Everything a client might want to react to about a [`crate::ConferenceCall`].
#[derive(Debug, Clone)]
pub enum ConferenceEvent {
    /// A stream (or a recording target) reached EOF - same meaning as
    /// [`crate::CallEvent::StreamEnded`].
    StreamEnded(StreamType, StreamDevice),
    /// The verification emoji fingerprint changed. Show this to the user
    /// so they can compare it with other participants out of band -
    /// that comparison *is* the E2E guarantee, ntgcalls can't do it for
    /// you. Also available on demand via
    /// [`crate::ConferenceCall::fingerprint_emojis`].
    FingerprintUpdated(String),
    /// You were removed from (or otherwise left) the conference.
    Left,
    /// The participant set changed (someone joined or left). There's no
    /// P2P-style "they picked up" signal in the conference/group-call
    /// model - everyone just streams into a shared room - so this is the
    /// closest practical equivalent. Fires from `on_request_participants`,
    /// which ntgcalls calls whenever it needs a fresh SSRC mapping, which
    /// in practice means the participant set just changed. If you want to
    /// hold off streaming media until someone else has actually joined,
    /// start with `media: None` and call [`crate::ConferenceCall::set_sources`] the
    /// first time this fires. It also updates the camera / mute state
    /// Telegram shows for you, so this works for video too. If the other
    /// side still shows no video, start with a placeholder camera
    /// (`MediaDescription { camera: Some(Media::external_video(..)), .. }`)
    /// instead: that makes the join itself announce video, and `set_sources` then
    /// swaps in the real source.
    ParticipantsChanged,
    /// Raw decoded media frames. `mode` is `Capture` (your own outgoing
    /// audio/video, as it's about to be sent) or `Playback` (someone
    /// else's, after E2E decryption and decode). Each `Frame.ssrc`
    /// identifies which participant a `Playback` frame came from - fetch
    /// the current ssrc->user_id mapping yourself with
    /// `mtproto::get_participants` (`GroupCallParticipant.source` is the
    /// ssrc, `.peer` is who it belongs to) if you need to attribute frames
    /// to people, this crate doesn't cache that mapping for you.
    ///
    /// This is the only way to capture/record a conference locally -
    /// conferences don't support Telegram's server-side recording
    /// (`phone.toggleGroupCallRecord` is a video-chat/livestream-only
    /// feature), since the server never has the keys to decrypt E2E media.
    /// "Saving" is entirely on you: `data` is raw decoded bytes (PCM audio
    /// / raw video per `frame_data`'s dimensions), not a file - write it
    /// yourself, pipe it into an encoder, whatever you need. Fires at
    /// media rate (tens of times a second per active source), so keep the
    /// handler cheap; it runs inside the actor's own Tokio context, so
    /// `tokio::spawn` a task for any real I/O rather than doing it inline.
    Frames {
        mode: StreamMode,
        device: StreamDevice,
        frames: Vec<Frame>,
    },
    /// A participant's media source appeared, changed state, or
    /// disappeared - `RemoteSource.ssrc` matches `Frame.ssrc` above.
    RemoteSourceChanged(RemoteSource),
    /// Your own mute / pause / camera / screen state changed. Pushed to
    /// Telegram on a best-effort basis (failures are logged, not fatal).
    MediaStateChanged(MediaState),
    /// A message from another participant, already decrypted. Conference
    /// messages are end-to-end encrypted by ntgcalls with the call's key,
    /// so only people currently in the conference can read them. `data` is
    /// the raw decrypted payload; messages sent with
    /// [`crate::ConferenceCall::send_message`] are UTF-8 text, see
    /// [`ConferenceEvent::message_text`]. Needs the conference to be
    /// registered as middleware ([`crate::ConferenceCalls`]) or fed by hand with
    /// [`crate::ConferenceCall::apply_encrypted_message`].
    Message { from_user_id: i64, data: Vec<u8> },
    /// Who holds the conference key now, as ntgcalls sees the chain. A
    /// participant missing here cannot decrypt your media yet.
    KeyHolders(Vec<i64>),
    /// Participants that left but were still in the key chain; they were
    /// removed from it automatically.
    StaleRemoved(Vec<i64>),
    /// The key chain failed and the conference was joined again, keeping
    /// your sources. Happens automatically, or from
    /// [`crate::ConferenceCall::rejoin`].
    Rejoined,
}

impl ConferenceEvent {
    /// For [`ConferenceEvent::Message`]: the payload as text, if it is valid
    /// UTF-8. `None` for every other event.
    pub fn message_text(&self) -> Option<String> {
        match self {
            ConferenceEvent::Message { data, .. } => String::from_utf8(data.clone()).ok(),
            _ => None,
        }
    }
}
