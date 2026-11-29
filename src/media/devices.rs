use ntgcalls::{
    AudioDescription, DeviceInfo, Format, MediaDevices, MediaSource, NTgCalls, VideoDescription,
};

use super::*;

impl Media {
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
