use crate::ffmpeg::Binaries;
use crate::media::{AudioQuality, VideoQuality};

use super::Calls;

#[derive(Clone, Default)]
pub(super) struct Defaults {
    pub(super) audio: Option<AudioQuality>,
    pub(super) video: Option<VideoQuality>,
    pub(super) binaries: Binaries,
}

/// Settings for [`Calls`]. Start with [`Calls::builder`].
///
/// ```rust,no_run
/// # use tgcalls::{AudioQuality, Calls, VideoQuality};
/// # fn example(client: ferogram::Client) {
/// let calls = Calls::builder(client)
///     .max_concurrent(50)
///     .audio(AudioQuality::STUDIO)
///     .video(VideoQuality::FHD_1080)
///     .ffmpeg("/usr/local/bin/ffmpeg")
///     .build();
/// # }
/// ```
pub struct CallsBuilder {
    client: ferogram::Client,
    max_concurrent: Option<usize>,
    defaults: Defaults,
}

impl CallsBuilder {
    pub(super) fn new(client: ferogram::Client) -> Self {
        Self {
            client,
            max_concurrent: None,
            defaults: Defaults::default(),
        }
    }

    /// Caps how many chats can have a live worker at once. `play`, `seek` and
    /// `record` return [`TgCallsError::TooManyConcurrentCalls`] past the cap,
    /// and chats already active are unaffected. Each chat costs one OS thread.
    ///
    /// [`TgCallsError::TooManyConcurrentCalls`]: crate::TgCallsError::TooManyConcurrentCalls
    pub fn max_concurrent(mut self, limit: usize) -> Self {
        self.max_concurrent = Some(limit);
        self
    }

    /// Audio quality for any `play` or `seek` source that did not pick its own.
    pub fn audio(mut self, quality: AudioQuality) -> Self {
        self.defaults.audio = Some(quality);
        self
    }

    /// Video quality for any `play` or `seek` source that did not pick its own.
    pub fn video(mut self, quality: VideoQuality) -> Self {
        self.defaults.video = Some(quality);
        self
    }

    pub fn ffmpeg(mut self, path: impl Into<String>) -> Self {
        self.defaults.binaries.ffmpeg = path.into();
        self
    }

    pub fn ffprobe(mut self, path: impl Into<String>) -> Self {
        self.defaults.binaries.ffprobe = path.into();
        self
    }

    pub fn build(self) -> Calls {
        Calls::from_parts(self.client, self.max_concurrent, self.defaults)
    }
}
