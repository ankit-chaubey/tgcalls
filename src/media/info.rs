use std::path::Path;
use std::time::Duration;

use ntgcalls::{MediaInfo, NTgCalls, StreamMode};

pub(crate) struct AudioTrack {
    pub codec: String,
    pub native: bool,
}

pub(crate) struct VideoTrack {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub native: bool,
}

#[derive(Default)]
pub(crate) struct Info {
    pub audio: Option<AudioTrack>,
    pub video: Option<VideoTrack>,
    pub duration: Option<Duration>,
    pub known: bool,
}

pub(crate) async fn inspect(path: &str, ffprobe: Option<&str>) -> Info {
    if let Some(info) = native(path).await {
        return info;
    }
    let (path, bin) = (path.to_owned(), ffprobe.map(str::to_owned));
    tokio::task::spawn_blocking(move || {
        bin.and_then(|bin| crate::ffmpeg::probe(&bin, &path))
            .unwrap_or_default()
    })
    .await
    .expect("media probe panicked")
}

async fn native(path: &str) -> Option<Info> {
    if !Path::new(path).is_file() {
        return None;
    }
    NTgCalls::get_media_info(path, StreamMode::Capture)
        .await
        .ok()
        .map(from_native)
}

fn from_native(info: MediaInfo) -> Info {
    Info {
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
    }
}

pub(crate) fn duration(seconds: f64) -> Option<Duration> {
    (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_file_has_no_tracks() {
        let info = inspect("/definitely/not/here.mp3", None).await;
        assert!(info.audio.is_none() && info.video.is_none());
    }
}
