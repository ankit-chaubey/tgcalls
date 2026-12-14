//! Telegram voice and video calls on top of `ntgcalls` and `ferogram`.
//!
//! [`Calls`] is the manager most bots want: one value, a chat id on every
//! method, each call on its own thread. [`Call`] is a single group call you
//! drive yourself, [`P2PCall`] is a private call and [`ConferenceCall`] is
//! Telegram's E2E-encrypted conference. [`Media`] describes what to stream.
//!
//! # Where ffmpeg is needed
//!
//! ntgcalls reads and decodes most media itself and forwards Opus, H.264,
//! VP8, VP9, AV1 and H.265 as they are. ffmpeg is a fallback, not the default.
//!
//! | You have | Use | ffmpeg |
//! |---|---|---|
//! | A local audio or video file ntgcalls can read | `Calls::play`, `Media::audio` / `video` / `av` / `file` | no |
//! | A URL, a codec ntgcalls cannot read, or a seek | the same calls | yes, copying the stream when it is already Opus, H.264, H.265, VP8, VP9 or AV1 |
//! | Raw PCM or I420 file | `Media::pcm` / `i420` | no |
//! | Your own Opus packets or encoded frames | `Media::external().opus_audio(..)` / `.encoded_video(..)` | no |
//! | Your own raw PCM or I420 frames | `Media::external().audio(..)` / `.video(..)` | no |
//! | Microphone, camera, screen | `Media::device().mic(..)` / `.camera(..)` / `.screen(..)` | no |
//! | Recording to `.ogg` `.opus` `.wav` `.flac` `.m4a` `.mkv` `.webm` `.mp4` `.pcm` | `Media::record_audio` / `record_video` | no |
//! | Recording to anything else, like `.mp3` | the same calls | yes |
//!
//! # Controls
//!
//! Every call type has the same controls, behind the [`CallControls`] trait:
//! `mute`, `unmute`, `pause`, `resume`, `set_audio`, `set_video`,
//! `set_screen`, `set_sources`, `send_external_frame`, `add_incoming_video`
//! and a few getters. Changing one slot keeps the others, and your state is
//! pushed to Telegram for you.
//!
//! # Not included
//!
//! Group calls do not reconnect on their own. [`Call::connection_mode`] tells
//! you when you dropped to relay. Conferences rejoin after an E2E failure,
//! see [`ConferenceEvent::Rejoined`].

mod calls;
mod conference;
mod controls;
mod error;
mod ffmpeg;
mod group;
mod id;
mod media;
mod mtproto;
mod p2p;

use std::time::Instant;

pub use calls::{CallStatus, Calls, CallsBuilder, Event, Events, Progress};
pub use conference::{
    incoming_conference_call, migrate_from_p2p, ConferenceCall, ConferenceCalls, ConferenceEvent,
    ConferenceInvite, ConferenceState, ConferenceTarget,
};
pub use controls::CallControls;
pub use error::TgCallsError;
pub use ffmpeg::Binaries;
pub use group::{Call, CallState, GroupEvent, ParticipantAction};
pub use id::ChatId;
pub use media::{
    Acceleration, AudioQuality, Devices, External, Media, Resolved, Source, VideoQuality,
};

#[deprecated(note = "renamed to GroupEvent")]
pub type CallEvent = GroupEvent;
pub use mtproto::{parse_conference_link, send_p2p_signaling};
pub use p2p::{P2PCall, P2PCallState, P2PEvent};

pub use ntgcalls::{
    AudioDescription, AudioInfo, AuthParams, CallType, Codec, ConnectionMode, DeviceInfo, DhConfig,
    Format, FrameData, GpuInfo, HdrMapping, MediaDescription, MediaDevices, MediaInfo,
    MediaSegmentPartStatus, MediaSource, MediaState, NTgCalls, RTCServer, SsrcGroup, StreamDevice,
    StreamMode, StreamStatus, StreamType, VideoDescription, VideoInfo,
};

/// Round-trip time to the native ntgcalls layer, in milliseconds.
pub fn ping_ms() -> Result<f64, TgCallsError> {
    let start = Instant::now();
    NTgCalls::ping()?;
    Ok(start.elapsed().as_secs_f64() * 1000.0)
}
