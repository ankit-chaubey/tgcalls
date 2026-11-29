mod cmd;
mod probe;

pub(crate) use cmd::*;
pub(crate) use probe::probe;

/// Where to find the ffmpeg and ffprobe programs. Defaults to whatever is on `PATH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binaries {
    pub ffmpeg: String,
    pub ffprobe: String,
}

impl Default for Binaries {
    fn default() -> Self {
        Self {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
        }
    }
}
