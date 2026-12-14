//! Media sources: files, URLs, devices, raw and external frames, and recordings.

mod acceleration;
mod devices;
mod external;
pub(crate) mod info;
mod quality;
mod record;
mod source;

use std::ops::{Deref, DerefMut};
use std::path::Path;

use ntgcalls::{
    AudioDescription, Format, MediaDescription, MediaInfo, MediaSource, NTgCalls, StreamMode,
    VideoDescription,
};

use crate::error::TgCallsError;
use crate::ffmpeg;

pub use acceleration::Acceleration;
pub use devices::Devices;
pub use external::External;
pub use quality::{AudioQuality, VideoQuality};
pub use source::{Resolved, Source};

/// A set of streams to play or record: any mix of microphone, speaker, camera and screen.
#[derive(Clone, Debug)]
pub struct Media(MediaDescription);

impl Media {
    /// Full control over a file or URL: qualities, tracks, seeking, routing.
    pub fn file(path: impl Into<String>) -> Source {
        Source::new(path)
    }

    /// The audio of a file or URL.
    pub async fn audio(path: impl Into<String>) -> Self {
        Source::new(path).audio_only().build().await.into()
    }

    /// The video of a file or URL, fit into `quality`.
    pub async fn video(path: impl Into<String>, quality: VideoQuality) -> Self {
        Source::new(path)
            .video(quality)
            .video_only()
            .build()
            .await
            .into()
    }

    /// The audio and video of one file or URL. For separate files, combine [`Media::audio`] and [`Media::video`].
    pub async fn av(path: impl Into<String>, quality: VideoQuality) -> Self {
        Source::new(path).video(quality).build().await.into()
    }

    /// A raw s16le PCM file in the format `quality` describes.
    pub fn pcm(path: impl Into<String>, quality: AudioQuality) -> Self {
        Self(MediaDescription {
            microphone: Some(audio_file(path.into(), quality, Format::Pcm)),
            ..empty()
        })
    }

    /// A raw I420 file already at `quality`'s size and fps; never rescaled.
    pub fn i420(path: impl Into<String>, quality: VideoQuality) -> Self {
        Self(MediaDescription {
            camera: Some(video_file(path.into(), quality, Format::I420)),
            ..empty()
        })
    }

    /// What ntgcalls finds in a file when playing it (`Capture`), or what a recording to that path would get (`Playback`).
    pub async fn info(path: &str, mode: StreamMode) -> Result<MediaInfo, TgCallsError> {
        Ok(NTgCalls::get_media_info(path, mode).await?)
    }

    pub fn into_raw(self) -> MediaDescription {
        self.0
    }

    pub fn into_microphone(self) -> Option<AudioDescription> {
        self.0.microphone
    }

    pub fn into_camera(self) -> Option<VideoDescription> {
        self.0.camera
    }

    pub fn into_screen(self) -> Option<VideoDescription> {
        self.0.screen
    }

    /// Sets the Opus bitrate, in bits per second, of the microphone stream.
    pub fn bitrate(mut self, bits_per_second: u32) -> Self {
        if let Some(mic) = self.0.microphone.as_mut() {
            mic.bitrate = Some(bits_per_second);
        }
        self
    }

    /// For recordings: how long ntgcalls may hold incoming packets back to order them and conceal gaps, in milliseconds (default 1000).
    pub fn max_delay(mut self, milliseconds: u32) -> Self {
        for audio in [self.0.microphone.as_mut(), self.0.speaker.as_mut()]
            .into_iter()
            .flatten()
        {
            audio.max_delay_ms = Some(milliseconds);
        }
        self
    }

    pub fn with_microphone(mut self, audio: AudioDescription) -> Self {
        self.0.microphone = Some(audio);
        self
    }

    pub fn with_camera(mut self, video: VideoDescription) -> Self {
        self.0.camera = Some(video);
        self
    }

    pub fn with_screen(mut self, video: VideoDescription) -> Self {
        self.0.screen = Some(video);
        self
    }
}

impl Deref for Media {
    type Target = MediaDescription;

    fn deref(&self) -> &MediaDescription {
        &self.0
    }
}

impl DerefMut for Media {
    fn deref_mut(&mut self) -> &mut MediaDescription {
        &mut self.0
    }
}

impl From<MediaDescription> for Media {
    fn from(raw: MediaDescription) -> Self {
        Self(raw)
    }
}

impl From<Media> for MediaDescription {
    fn from(media: Media) -> Self {
        media.0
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

fn video(
    media_source: MediaSource,
    quality: VideoQuality,
    input: String,
    keep_open: bool,
    format: Option<Format>,
) -> VideoDescription {
    VideoDescription {
        media_source,
        width: quality.width,
        height: quality.height,
        fps: quality.fps,
        input,
        keep_open,
        format,
        decoder: String::new(),
        encoder: String::new(),
        hdr: None,
        adaptive_fps: None,
    }
}

fn video_file(path: String, quality: VideoQuality, format: Format) -> VideoDescription {
    video(MediaSource::File, quality, path, false, Some(format))
}
