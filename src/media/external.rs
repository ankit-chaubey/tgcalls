use ntgcalls::{
    AudioDescription, Codec, Format, FrameData, MediaSource, VideoDescription, VideoRotation,
};

use super::*;

impl Media {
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
