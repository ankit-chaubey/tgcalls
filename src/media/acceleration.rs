use ntgcalls::{HdrMapping, VideoDescription};

/// Where one video is decoded and re-encoded. The default leaves every choice to ntgcalls.
///
/// ```
/// # use tgcalls::{Acceleration, HdrMapping};
/// let software = Acceleration::software();
/// let gpu = Acceleration::new().decoder("cuda:0").hdr(HdrMapping::Cpu);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Acceleration {
    decoder: Option<String>,
    encoder: Option<String>,
    hdr: Option<HdrMapping>,
    adaptive_fps: Option<bool>,
}

impl Acceleration {
    /// The id ntgcalls takes to mean "no GPU".
    pub const SOFTWARE: &'static str = "software";

    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes and encodes on the CPU.
    pub fn software() -> Self {
        Self::new().decoder(Self::SOFTWARE).encoder(Self::SOFTWARE)
    }

    /// Decodes on this GPU, an id such as `cuda:0` or `vaapi:0`, or [`Acceleration::SOFTWARE`].
    pub fn decoder(mut self, id: impl Into<String>) -> Self {
        self.decoder = Some(id.into());
        self
    }

    /// Re-encodes on this GPU, or [`Acceleration::SOFTWARE`].
    pub fn encoder(mut self, id: impl Into<String>) -> Self {
        self.encoder = Some(id.into());
        self
    }

    /// How HDR video is mapped down to SDR.
    pub fn hdr(mut self, mapping: HdrMapping) -> Self {
        self.hdr = Some(mapping);
        self
    }

    /// Lowers the re-encoded frame rate when the call's bandwidth is too low for the resolution. On by default.
    pub fn adaptive_fps(mut self, on: bool) -> Self {
        self.adaptive_fps = Some(on);
        self
    }

    pub(super) fn apply(&self, mut video: VideoDescription) -> VideoDescription {
        video.decoder = self.decoder.clone().unwrap_or_default();
        video.encoder = self.encoder.clone().unwrap_or_default();
        video.hdr = self.hdr;
        video.adaptive_fps = self.adaptive_fps;
        video
    }
}
