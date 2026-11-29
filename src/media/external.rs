use ntgcalls::{
    AudioDescription, Codec, Format, FrameData, MediaSource, VideoDescription, VideoRotation,
};

use super::*;

impl Media {
    /// Streams you feed yourself with `send_external_frame`.
    pub fn external() -> External {
        External(Media(empty()))
    }

    pub fn opus_frame() -> FrameData {
        frame(Codec::Opus, false, 0, 0)
    }

    /// `keyframe` must be true for keyframes (IDR for H.264), or receivers
    /// cannot start decoding.
    pub fn video_frame(codec: Codec, keyframe: bool, width: u16, height: u16) -> FrameData {
        frame(codec, keyframe, width, height)
    }
}

/// Builder for external streams. Start with [`Media::external`].
pub struct External(Media);

impl External {
    /// Raw PCM frames.
    pub fn audio(mut self, sample_rate: u32, channels: u8) -> Self {
        self.0 .0.microphone = Some(external_audio(sample_rate, channels, Format::Pcm));
        self
    }

    /// Opus packets, framed with [`Media::opus_frame`].
    pub fn opus_audio(mut self, channels: u8) -> Self {
        self.0 .0.microphone = Some(external_audio(48_000, channels, Format::Ogg));
        self
    }

    /// Raw I420 frames.
    pub fn video(mut self, width: i16, height: i16, fps: u8) -> Self {
        self.0 .0.camera = Some(external_video(width, height, fps, Format::I420));
        self
    }

    /// Encoded H.264, VP8, VP9 or AV1 frames, framed with [`Media::video_frame`].
    pub fn encoded_video(mut self, width: i16, height: i16, fps: u8) -> Self {
        self.0 .0.camera = Some(external_video(width, height, fps, Format::Matroska));
        self
    }

    /// The same raw I420 frames as a screen share.
    pub fn screen(mut self, width: i16, height: i16, fps: u8) -> Self {
        self.0 .0.screen = Some(external_video(width, height, fps, Format::I420));
        self
    }

    pub fn build(self) -> Media {
        self.0
    }
}

impl From<External> for Media {
    fn from(external: External) -> Self {
        external.0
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
