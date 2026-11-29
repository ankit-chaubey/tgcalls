use ntgcalls::{
    AudioDescription, DeviceInfo, Format, MediaDevices, MediaSource, NTgCalls, VideoDescription,
};

use super::*;

impl Media {
    pub fn list_devices() -> Result<MediaDevices, TgCallsError> {
        Ok(NTgCalls::get_media_devices()?)
    }

    /// Microphone, speaker, camera and desktop capture, one call each.
    pub fn device() -> Devices {
        Devices(Media(empty()))
    }

    /// Desktop capture at `quality`.
    pub fn screen(quality: VideoQuality) -> Self {
        Self::device().screen(quality).build()
    }
}

/// Builder for capture devices. Start with [`Media::device`].
pub struct Devices(Media);

impl Devices {
    pub fn mic(mut self, device: &DeviceInfo) -> Self {
        self.0 .0.microphone = Some(device_audio(device));
        self
    }

    /// A physical speaker as the destination of the call's incoming audio.
    /// It goes in the microphone slot; use it with `StreamMode::Playback`.
    pub fn speaker(self, device: &DeviceInfo) -> Self {
        self.mic(device)
    }

    pub fn camera(mut self, device: &DeviceInfo, quality: VideoQuality) -> Self {
        self.0 .0.camera = Some(VideoDescription {
            media_source: MediaSource::Device,
            width: quality.width,
            height: quality.height,
            fps: quality.fps,
            input: device.metadata.clone(),
            keep_open: true,
            format: None,
        });
        self
    }

    pub fn screen(mut self, quality: VideoQuality) -> Self {
        self.0 .0.screen = Some(VideoDescription {
            media_source: MediaSource::Desktop,
            width: quality.width,
            height: quality.height,
            fps: quality.fps,
            input: String::new(),
            keep_open: false,
            format: None,
        });
        self
    }

    pub fn build(self) -> Media {
        self.0
    }
}

impl From<Devices> for Media {
    fn from(devices: Devices) -> Self {
        devices.0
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
