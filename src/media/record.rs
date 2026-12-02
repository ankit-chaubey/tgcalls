use ntgcalls::{
    AudioDescription, Format, MediaDescription, MediaInfo, MediaSource, NTgCalls, StreamMode,
    VideoDescription,
};

use super::*;

impl Media {
    /// Records the call's incoming audio.
    pub async fn record_audio(path: impl Into<String>) -> Self {
        let path = path.into();
        let quality = AudioQuality::HIGH;
        let microphone =
            match sink(&path, &["pcm", "raw"], Format::Pcm, |i| i.audio.is_some()).await {
                Some(format) => audio_file(path, quality, format),
                None => AudioDescription {
                    media_source: MediaSource::Shell,
                    input: ffmpeg::encode_pcm(&ffmpeg::Binaries::default().ffmpeg, &path, quality),
                    ..audio_file(String::new(), quality, Format::Pcm)
                },
            };
        Self(MediaDescription {
            microphone: Some(microphone),
            ..empty()
        })
    }

    /// Records the call's incoming camera video.
    pub async fn record_video(path: impl Into<String>, quality: VideoQuality) -> Self {
        Self(MediaDescription {
            camera: Some(record_video(path.into(), quality).await),
            ..empty()
        })
    }

    /// [`Media::record_video`] for an incoming screen share.
    pub async fn record_screen(path: impl Into<String>, quality: VideoQuality) -> Self {
        Self(MediaDescription {
            screen: Some(record_video(path.into(), quality).await),
            ..empty()
        })
    }
}

async fn record_video(path: String, quality: VideoQuality) -> VideoDescription {
    match sink(&path, &["yuv", "i420"], Format::I420, |i| i.video.is_some()).await {
        Some(format) => video_file(path, quality, format),
        None => {
            let (width, height) = (
                quality.width.max(2) as u32 & !1,
                quality.height.max(2) as u32 & !1,
            );
            VideoDescription {
                media_source: MediaSource::Shell,
                input: ffmpeg::encode_i420(
                    &ffmpeg::Binaries::default().ffmpeg,
                    &path,
                    width,
                    height,
                    quality.fps,
                ),
                ..video_file(String::new(), quality, Format::I420)
            }
        }
    }
}

async fn sink(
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
        .await
        .is_ok_and(|info| holds(&info))
        .then_some(Format::Auto)
}
