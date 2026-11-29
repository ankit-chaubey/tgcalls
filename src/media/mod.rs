//! Media sources: files, URLs, devices, raw and external frames, and
//! recordings. ffmpeg is a fallback here, never the default; see [`Source`].

mod devices;
mod external;
pub(crate) mod info;
mod quality;
mod record;
mod source;

use std::path::Path;

use ntgcalls::{
    AudioDescription, Format, MediaDescription, MediaInfo, MediaSource, NTgCalls, StreamMode,
    VideoDescription,
};

use crate::error::TgCallsError;
use crate::ffmpeg;

pub use quality::{AudioQuality, VideoQuality};
pub use source::{Resolved, Source};

pub struct Media;

impl Media {
    /// Full control over a file or URL: qualities, tracks, seeking, routing.
    pub fn file(path: impl Into<String>) -> Source {
        Source::new(path)
    }

    /// The audio of a file or URL.
    pub fn audio(path: impl Into<String>) -> MediaDescription {
        Source::new(path).audio_only().build()
    }

    /// The video of a file or URL, fit into `quality`.
    pub fn video(path: impl Into<String>, quality: VideoQuality) -> MediaDescription {
        Source::new(path).video(quality).video_only().build()
    }

    /// The audio and video of one file or URL. For separate files, combine
    /// [`Media::audio`] and [`Media::video`].
    pub fn av(path: impl Into<String>, quality: VideoQuality) -> MediaDescription {
        Source::new(path).video(quality).build()
    }

    /// A raw s16le PCM file in the format `quality` describes.
    pub fn pcm(path: impl Into<String>, quality: AudioQuality) -> MediaDescription {
        MediaDescription {
            microphone: Some(audio_file(path.into(), quality, Format::Pcm)),
            ..empty()
        }
    }

    /// A raw I420 file already at `quality`'s size and fps; never rescaled.
    pub fn i420(path: impl Into<String>, quality: VideoQuality) -> MediaDescription {
        MediaDescription {
            camera: Some(video_file(path.into(), quality, Format::I420)),
            ..empty()
        }
    }

    /// What ntgcalls finds in a file when playing it (`Capture`), or what a
    /// recording to that path would get (`Playback`).
    pub fn info(path: &str, mode: StreamMode) -> Result<MediaInfo, TgCallsError> {
        Ok(NTgCalls::get_media_info(path, mode)?)
    }

    /// Sets the Opus bitrate, in bits per second, of a whole description.
    pub fn with_audio_bitrate(
        mut media: MediaDescription,
        bits_per_second: u32,
    ) -> MediaDescription {
        if let Some(mic) = media.microphone.as_mut() {
            mic.bitrate = Some(bits_per_second);
        }
        media
    }

    pub fn audio_bitrate(mut audio: AudioDescription, bits_per_second: u32) -> AudioDescription {
        audio.bitrate = Some(bits_per_second);
        audio
    }

    /// For recordings: how long ntgcalls may hold incoming packets back to
    /// order them and conceal gaps, in milliseconds (default 1000).
    pub fn with_max_delay(mut media: MediaDescription, milliseconds: u32) -> MediaDescription {
        for audio in [media.microphone.as_mut(), media.speaker.as_mut()]
            .into_iter()
            .flatten()
        {
            audio.max_delay_ms = Some(milliseconds);
        }
        media
    }
}

fn empty() -> MediaDescription {
    MediaDescription {
        microphone: None,
        speaker: None,
        camera: None,
        screen: None,
    }
}

fn audio_file(path: String, quality: AudioQuality, format: Format) -> AudioDescription {
    AudioDescription {
        media_source: MediaSource::File,
        sample_rate: quality.sample_rate,
        channel_count: quality.channels,
        input: path,
        keep_open: false,
        bitrate: quality.bitrate,
        format: Some(format),
        max_delay_ms: None,
    }
}

fn video_file(path: String, quality: VideoQuality, format: Format) -> VideoDescription {
    VideoDescription {
        media_source: MediaSource::File,
        width: quality.width,
        height: quality.height,
        fps: quality.fps,
        input: path,
        keep_open: false,
        format: Some(format),
    }
}
