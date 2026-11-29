/// How audio is delivered: the rate and channel count it is decoded to, and
/// the Opus bitrate it is sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioQuality {
    pub sample_rate: u32,
    pub channels: u8,
    pub bitrate: Option<u32>,
}

impl AudioQuality {
    pub const MASTER: Self = Self::new(96_000, 2, Some(510_000));
    pub const STUDIO: Self = Self::new(96_000, 2, Some(192_000));
    pub const HIGH: Self = Self::new(48_000, 2, Some(128_000));
    pub const MEDIUM: Self = Self::new(36_000, 1, None);
    pub const LOW: Self = Self::new(24_000, 1, None);
    pub const VOICE: Self = Self::new(48_000, 1, None);

    pub const fn new(sample_rate: u32, channels: u8, bitrate: Option<u32>) -> Self {
        Self {
            sample_rate,
            channels,
            bitrate,
        }
    }

    pub const fn bitrate(mut self, bits_per_second: u32) -> Self {
        self.bitrate = Some(bits_per_second);
        self
    }
}

impl Default for AudioQuality {
    fn default() -> Self {
        Self::HIGH
    }
}

/// The largest picture a video is sent at. Sources are fit into the box,
/// keeping their aspect ratio, and never scaled up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoQuality {
    pub width: i16,
    pub height: i16,
    pub fps: u8,
}

impl VideoQuality {
    pub const UHD_4K: Self = Self::new(3840, 2160, 60);
    pub const QHD_2K: Self = Self::new(2560, 1440, 60);
    pub const FHD_1080: Self = Self::new(1920, 1080, 60);
    pub const HD_720: Self = Self::new(1280, 720, 30);
    pub const SD_480: Self = Self::new(854, 480, 30);
    pub const SD_360: Self = Self::new(640, 360, 30);

    pub const fn new(width: i16, height: i16, fps: u8) -> Self {
        Self { width, height, fps }
    }

    pub(super) fn fit(self, width: u32, height: u32) -> (u32, u32) {
        let (box_w, box_h) = (self.width.max(2) as u32, self.height.max(2) as u32);
        let (width, height) = (width.max(2), height.max(2));
        let scale = (box_w as f64 / width as f64)
            .min(box_h as f64 / height as f64)
            .min(1.0);
        let even = |v: f64| ((v.round() as u32) & !1).max(2);
        (even(width as f64 * scale), even(height as f64 * scale))
    }
}

impl Default for VideoQuality {
    fn default() -> Self {
        Self::HD_720
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_match_pytgcalls() {
        assert_eq!(AudioQuality::MASTER.bitrate, Some(510_000));
        assert_eq!(AudioQuality::VOICE.channels, 1);
        assert_eq!(VideoQuality::FHD_1080.fps, 60);
        assert_eq!(VideoQuality::SD_480.width, 854);
    }

    #[test]
    fn fit_keeps_ratio_and_never_upscales() {
        let hd = VideoQuality::HD_720;
        assert_eq!(hd.fit(1920, 1080), (1280, 720));
        assert_eq!(hd.fit(320, 240), (320, 240));
        assert_eq!(hd.fit(1080, 1920), (404, 720));
        assert_eq!(hd.fit(1281, 721).0 % 2, 0);
    }

    #[test]
    fn bitrate_overrides_a_preset() {
        assert_eq!(AudioQuality::VOICE.bitrate(24_000).bitrate, Some(24_000));
    }
}
