use std::time::Duration;

use ntgcalls::{AudioDescription, Format, MediaDescription, MediaSource, VideoDescription};

use super::info::{inspect, AudioTrack, Info, VideoTrack};
use super::quality::{AudioQuality, VideoQuality};
use crate::ffmpeg::{self, Binaries};

const COPYABLE_VIDEO: [&str; 4] = ["h264", "vp8", "vp9", "av1"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tracks {
    All,
    Audio,
    Video,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Auto,
    Ffmpeg,
    Decode,
}

/// A file or URL to play, and how. ntgcalls reads and decodes the file itself
/// when it can; ffmpeg only runs for what it cannot read, a URL, or a seek,
/// and then copies the stream untouched when it is already Opus, H.264, VP8,
/// VP9 or AV1.
///
/// ```no_run
/// # use tgcalls::{Media, VideoQuality};
/// let media = Media::file("clip.mkv").video(VideoQuality::FHD_1080).build();
/// ```
#[derive(Clone)]
pub struct Source {
    path: String,
    tracks: Tracks,
    route: Route,
    audio: Option<AudioQuality>,
    video: Option<VideoQuality>,
    binaries: Option<Binaries>,
    offset: Duration,
}

/// A [`Source`] made ready to play, with the duration found while probing.
pub struct Resolved {
    pub media: MediaDescription,
    pub duration: Option<Duration>,
}

impl Source {
    pub(super) fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            tracks: Tracks::All,
            route: Route::Auto,
            audio: None,
            video: None,
            binaries: None,
            offset: Duration::ZERO,
        }
    }

    pub fn audio(mut self, quality: AudioQuality) -> Self {
        self.audio = Some(quality);
        self
    }

    pub fn video(mut self, quality: VideoQuality) -> Self {
        self.video = Some(quality);
        self
    }

    /// Uses these ffmpeg and ffprobe programs instead of the ones on `PATH`.
    pub fn binaries(mut self, binaries: Binaries) -> Self {
        self.binaries = Some(binaries);
        self
    }

    pub(crate) fn or_defaults(
        mut self,
        audio: Option<AudioQuality>,
        video: Option<VideoQuality>,
        binaries: &Binaries,
    ) -> Self {
        self.audio = self.audio.or(audio);
        self.video = self.video.or(video);
        self.binaries.get_or_insert_with(|| binaries.clone());
        self
    }

    pub fn audio_only(mut self) -> Self {
        self.tracks = Tracks::Audio;
        self
    }

    pub fn video_only(mut self) -> Self {
        self.tracks = Tracks::Video;
        self
    }

    /// Starts `offset` into the source. Needs ffmpeg, as ntgcalls cannot seek.
    pub fn seek(mut self, offset: Duration) -> Self {
        self.offset = offset;
        self
    }

    /// Reads through ffmpeg even when ntgcalls could read the file itself.
    pub fn ffmpeg(mut self) -> Self {
        self.route = Route::Ffmpeg;
        self
    }

    /// Always decodes through ffmpeg to raw PCM and I420, never copies.
    pub fn decode(mut self) -> Self {
        self.route = Route::Decode;
        self
    }

    /// Builds the media now. Probes a local file through ntgcalls and
    /// anything else through ffprobe, which blocks briefly: use
    /// [`Source::resolve`] from async code.
    pub fn build(&self) -> MediaDescription {
        self.plan(&inspect(
            &self.path,
            (self.tracks != Tracks::Audio)
                .then(|| self.tools().ffprobe.clone())
                .as_deref(),
        ))
    }

    /// [`Source::build`] off the async runtime, with the duration.
    pub async fn resolve(self) -> Resolved {
        tokio::task::spawn_blocking(move || {
            let info = inspect(&self.path, Some(&self.tools().ffprobe));
            Resolved {
                media: self.plan(&info),
                duration: info.duration,
            }
        })
        .await
        .expect("media probe panicked")
    }

    fn plan(&self, info: &Info) -> MediaDescription {
        let wants = |tracks| self.tracks == Tracks::All || self.tracks == tracks;
        let audio = wants(Tracks::Audio) && (!info.known || info.audio.is_some());
        let video = wants(Tracks::Video) && (!info.known || info.video.is_some());
        let audio = audio || (!video && self.tracks != Tracks::Video);
        MediaDescription {
            microphone: audio.then(|| self.audio_stream(info.audio.as_ref())),
            speaker: None,
            camera: video.then(|| self.video_stream(info.video.as_ref())),
            screen: None,
        }
    }

    fn tools(&self) -> Binaries {
        self.binaries.clone().unwrap_or_default()
    }

    fn direct(&self) -> bool {
        self.route == Route::Auto && self.offset.is_zero()
    }

    fn audio_stream(&self, track: Option<&AudioTrack>) -> AudioDescription {
        let quality = self.audio.unwrap_or_default();
        let bin = self.tools().ffmpeg;
        let (media_source, format, input) = match track {
            Some(t) if t.native && self.direct() => {
                (MediaSource::File, Format::Auto, self.path.clone())
            }
            Some(t) if t.codec == "opus" && self.route != Route::Decode => (
                MediaSource::Shell,
                Format::Ogg,
                ffmpeg::ogg_copy(&bin, &self.path, self.offset),
            ),
            _ => (
                MediaSource::Shell,
                Format::Pcm,
                ffmpeg::pcm(&bin, &self.path, self.offset, quality),
            ),
        };
        AudioDescription {
            media_source,
            sample_rate: quality.sample_rate,
            channel_count: quality.channels,
            input,
            keep_open: false,
            bitrate: quality.bitrate,
            format: Some(format),
            max_delay_ms: None,
        }
    }

    fn video_stream(&self, track: Option<&VideoTrack>) -> VideoDescription {
        let quality = self.video.unwrap_or_default();
        let bin = self.tools().ffmpeg;
        let encoded = |media_source, format, input| VideoDescription {
            media_source,
            width: quality.width,
            height: quality.height,
            fps: quality.fps,
            input,
            keep_open: false,
            format: Some(format),
        };
        match track {
            Some(t) if t.native && self.direct() => {
                encoded(MediaSource::File, Format::Auto, self.path.clone())
            }
            Some(t)
                if COPYABLE_VIDEO.contains(&t.codec.as_str()) && self.route != Route::Decode =>
            {
                encoded(
                    MediaSource::Shell,
                    Format::Matroska,
                    ffmpeg::matroska_copy(&bin, &self.path, self.offset),
                )
            }
            _ => {
                let (width, height) = track.filter(|t| t.width > 0 && t.height > 0).map_or(
                    (
                        quality.width.max(2) as u32 & !1,
                        quality.height.max(2) as u32 & !1,
                    ),
                    |t| quality.fit(t.width, t.height),
                );
                VideoDescription {
                    media_source: MediaSource::Shell,
                    width: width as i16,
                    height: height as i16,
                    fps: quality.fps,
                    input: ffmpeg::i420(&bin, &self.path, self.offset, width, height, quality.fps),
                    keep_open: false,
                    format: Some(Format::I420),
                }
            }
        }
    }
}

impl From<&str> for Source {
    fn from(path: &str) -> Self {
        Self::new(path)
    }
}

impl From<String> for Source {
    fn from(path: String) -> Self {
        Self::new(path)
    }
}

impl From<&String> for Source {
    fn from(path: &String) -> Self {
        Self::new(path.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bins() -> Binaries {
        Binaries {
            ffmpeg: "/x/ffmpeg".into(),
            ffprobe: "/x/ffprobe".into(),
        }
    }

    #[test]
    fn defaults_fill_what_the_source_left_unset() {
        let media = Source::new("https://x.test/a.mp3")
            .audio_only()
            .or_defaults(Some(AudioQuality::VOICE), None, &bins())
            .plan(&Info::default());
        let mic = media.microphone.unwrap();
        assert_eq!(mic.channel_count, 1);
        assert!(mic.input.starts_with("/x/ffmpeg -v error"));
    }

    #[test]
    fn explicit_choices_win_over_defaults() {
        let media = Source::new("https://x.test/a.mp3")
            .audio_only()
            .audio(AudioQuality::STUDIO)
            .binaries(Binaries::default())
            .or_defaults(Some(AudioQuality::VOICE), None, &bins())
            .plan(&Info::default());
        let mic = media.microphone.unwrap();
        assert_eq!(mic.channel_count, 2);
        assert!(mic.input.starts_with("ffmpeg -v error"));
    }
}
