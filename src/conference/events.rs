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
    /// A stream (or a recording target) reached EOF, same meaning as [`crate::GroupEvent::StreamEnded`].
    StreamEnded(StreamType, StreamDevice),
    /// The verification emoji fingerprint changed.
    FingerprintUpdated(String),
    /// You were removed from (or otherwise left) the conference.
    Left,
    /// The participant set changed (someone joined or left).
    ParticipantsChanged,
    /// Raw decoded media frames.
    Frames {
        mode: StreamMode,
        device: StreamDevice,
        frames: Vec<Frame>,
    },
    /// A participant's media source appeared, changed state, or disappeared, `RemoteSource.ssrc` matches `Frame.ssrc` above.
    RemoteSourceChanged(RemoteSource),
    /// Your own mute / pause / camera / screen state changed.
    MediaStateChanged(MediaState),
    /// A message from another participant, already decrypted.
    Message { from_user_id: i64, data: Vec<u8> },
    /// Who holds the conference key now, as ntgcalls sees the chain.
    KeyHolders(Vec<i64>),
    /// Participants that left but were still in the key chain; they were removed from it automatically.
    StaleRemoved(Vec<i64>),
    /// The key chain failed and the conference was joined again, keeping your sources.
    Rejoined,
}

impl ConferenceEvent {
    /// For [`ConferenceEvent::Message`]: the payload as text, if it is valid UTF-8.
    pub fn message_text(&self) -> Option<String> {
        match self {
            ConferenceEvent::Message { data, .. } => String::from_utf8(data.clone()).ok(),
            _ => None,
        }
    }
}
