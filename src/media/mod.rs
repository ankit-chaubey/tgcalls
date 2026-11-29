//! Media sources: files, URLs, devices, raw and external frames, and
//! recordings. ffmpeg is a fallback here, never the default; see [`Source`].

mod ffmpeg;
mod info;
mod quality;
mod source;

use std::path::Path;

use ntgcalls::{
    AudioDescription, Codec, DeviceInfo, Format, FrameData, MediaDescription, MediaDevices,
    MediaInfo, MediaSource, NTgCalls, StreamMode, VideoDescription, VideoRotation,
};

use crate::error::TgCallsError;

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

    pub fn screen(quality: VideoQuality) -> VideoDescription {
        VideoDescription {
            media_source: MediaSource::Desktop,
            width: quality.width,
            height: quality.height,
            fps: quality.fps,
            input: String::new(),
            keep_open: false,
            format: None,
        }
    }

    pub fn list_devices() -> Result<MediaDevices, TgCallsError> {
        Ok(NTgCalls::get_media_devices()?)
    }

    pub fn microphone(device: &DeviceInfo) -> AudioDescription {
        device_audio(device)
    }

    /// A physical speaker as the destination of the call's incoming audio.
    /// Put it in `MediaDescription.microphone` and use `StreamMode::Playback`.
    pub fn speaker(device: &DeviceInfo) -> AudioDescription {
        device_audio(device)
    }

    pub fn camera(device: &DeviceInfo, quality: VideoQuality) -> VideoDescription {
        VideoDescription {
            media_source: MediaSource::Device,
            width: quality.width,
            height: quality.height,
            fps: quality.fps,
            input: device.metadata.clone(),
            keep_open: true,
            format: None,
        }
    }

    /// Raw PCM frames you feed with `send_external_frame`.
    pub fn external_audio(sample_rate: u32, channels: u8) -> AudioDescription {
        external_audio(sample_rate, channels, Format::Pcm)
    }

    /// Opus packets you feed with `send_external_frame`, framed with
    /// [`Media::opus_frame`].
    pub fn external_opus_audio(channels: u8) -> AudioDescription {
        external_audio(48_000, channels, Format::Ogg)
    }

    /// Raw I420 frames you feed with `send_external_frame`.
    pub fn external_video(width: i16, height: i16, fps: u8) -> VideoDescription {
        external_video(width, height, fps, Format::I420)
    }

    /// Encoded H.264, VP8, VP9 or AV1 frames you feed with
    /// `send_external_frame`, framed with [`Media::video_frame`].
    pub fn external_encoded_video(width: i16, height: i16, fps: u8) -> VideoDescription {
        external_video(width, height, fps, Format::Matroska)
    }

    pub fn opus_frame() -> FrameData {
        frame(Codec::Opus, false, 0, 0)
    }

    /// `keyframe` must be true for keyframes (IDR for H.264), or receivers
    /// cannot start decoding.
    pub fn video_frame(codec: Codec, keyframe: bool, width: u16, height: u16) -> FrameData {
        frame(codec, keyframe, width, height)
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

    /// Records the call's incoming audio. Use with `StreamMode::Playback`.
    ///
    /// ntgcalls writes `.ogg` `.opus` `.mkv` `.webm` `.mp4` `.m4a` `.wav`
    /// `.flac` by itself, and `.pcm` `.raw` as raw s16le. Any other
    /// extension, like `.mp3`, is encoded by ffmpeg.
    pub fn record_audio(path: impl Into<String>) -> MediaDescription {
        let path = path.into();
        let quality = AudioQuality::HIGH;
        let microphone = match sink(&path, &["pcm", "raw"], Format::Pcm, |i| i.audio.is_some()) {
            Some(format) => audio_file(path, quality, format),
            None => AudioDescription {
                media_source: MediaSource::Shell,
                input: ffmpeg::encode_pcm(&path, quality),
                ..audio_file(String::new(), quality, Format::Pcm)
            },
        };
        MediaDescription {
            microphone: Some(microphone),
            ..empty()
        }
    }

    /// Records the call's incoming camera video. Use with
    /// `StreamMode::Playback`. ntgcalls writes `.mkv` `.webm` `.mp4` by
    /// itself and `.yuv` `.i420` as raw I420; other extensions go through
    /// ffmpeg.
    pub fn record_video(path: impl Into<String>, quality: VideoQuality) -> MediaDescription {
        MediaDescription {
            camera: Some(record_video(path.into(), quality)),
            ..empty()
        }
    }

    /// [`Media::record_video`] for an incoming screen share.
    pub fn record_screen(path: impl Into<String>, quality: VideoQuality) -> MediaDescription {
        MediaDescription {
            screen: Some(record_video(path.into(), quality)),
            ..empty()
        }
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

fn device_audio(device: &DeviceInfo) -> AudioDescription {
    AudioDescription {
        media_source: MediaSource::Device,
        input: device.metadata.clone(),
        keep_open: true,
        format: None,
        ..audio_file(
            String::new(),
            AudioQuality::new(48_000, 2, None),
            Format::Pcm,
        )
    }
}

fn external_audio(sample_rate: u32, channels: u8, format: Format) -> AudioDescription {
    AudioDescription {
        media_source: MediaSource::External,
        keep_open: true,
        ..audio_file(
            String::new(),
            AudioQuality::new(sample_rate, channels, None),
            format,
        )
    }
}

fn external_video(width: i16, height: i16, fps: u8, format: Format) -> VideoDescription {
    VideoDescription {
        media_source: MediaSource::External,
        keep_open: true,
        ..video_file(String::new(), VideoQuality::new(width, height, fps), format)
    }
}

fn frame(codec: Codec, keyframe: bool, width: u16, height: u16) -> FrameData {
    FrameData {
        absolute_capture_timestamp_ms: 0,
        rotation: VideoRotation::VideoRotation0,
        width,
        height,
        codec,
        keyframe,
    }
}

fn record_video(path: String, quality: VideoQuality) -> VideoDescription {
    match sink(&path, &["yuv", "i420"], Format::I420, |i| i.video.is_some()) {
        Some(format) => video_file(path, quality, format),
        None => {
            let (width, height) = (
                quality.width.max(2) as u32 & !1,
                quality.height.max(2) as u32 & !1,
            );
            VideoDescription {
                media_source: MediaSource::Shell,
                input: ffmpeg::encode_i420(&path, width, height, quality.fps),
                ..video_file(String::new(), quality, Format::I420)
            }
        }
    }
}

/// The format ntgcalls writes `path` in by itself, or `None` when ffmpeg has
/// to do it.
fn sink(
    path: &str,
    raw: &[&str],
    raw_format: Format,
    holds: impl Fn(&MediaInfo) -> bool,
) -> Option<Format> {
    let extension = Path::new(path)
        .extension()?
        .to_string_lossy()
        .to_ascii_lowercase();
    if raw.contains(&extension.as_str()) {
        return Some(raw_format);
    }
    NTgCalls::get_media_info(path, StreamMode::Playback)
        .is_ok_and(|info| holds(&info))
        .then_some(Format::Auto)
}
