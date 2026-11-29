use std::path::Path;
use std::time::Duration;

use ntgcalls::{NTgCalls, StreamMode};

pub(crate) struct AudioTrack {
    pub codec: String,
    /// ntgcalls can read this track from the file itself.
    pub native: bool,
}

pub(crate) struct VideoTrack {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub native: bool,
}

/// What is inside a source. `known` is false when nothing could be probed,
/// in which case the caller's request decides what to play.
#[derive(Default)]
pub(crate) struct Info {
    pub audio: Option<AudioTrack>,
    pub video: Option<VideoTrack>,
    pub duration: Option<Duration>,
    pub known: bool,
}

/// Local files are probed by ntgcalls, which also says whether it can play
/// them without ffmpeg. Anything else, or a file ntgcalls rejects, goes to
/// ffprobe when `ffprobe` is set.
pub(crate) fn inspect(path: &str, ffprobe: Option<&str>) -> Info {
    native(path)
        .or_else(|| ffprobe.and_then(|bin| crate::ffmpeg::probe(bin, path)))
        .unwrap_or_default()
}

fn native(path: &str) -> Option<Info> {
    if !Path::new(path).is_file() {
        return None;
    }
    let info = NTgCalls::get_media_info(path, StreamMode::Capture).ok()?;
    Some(Info {
        audio: info.audio.map(|a| AudioTrack {
            native: a.supported,
            codec: a.codec,
        }),
        video: info.video.map(|v| VideoTrack {
            native: v.supported,
            codec: v.codec,
            width: u32::from(v.width),
            height: u32::from(v.height),
        }),
        duration: duration(info.duration_ms as f64 / 1000.0),
        known: true,
    })
}

pub(crate) fn duration(seconds: f64) -> Option<Duration> {
    (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_has_no_tracks() {
        let info = inspect("/definitely/not/here.mp3", None);
        assert!(info.audio.is_none() && info.video.is_none());
    }
}
