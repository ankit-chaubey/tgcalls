use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ntgcalls::{NTgCalls, StreamMode};

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

pub(super) struct AudioTrack {
    pub codec: String,
    /// ntgcalls can read this track from the file itself.
    pub native: bool,
}

pub(super) struct VideoTrack {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub native: bool,
}

/// What is inside a source. `known` is false when nothing could be probed,
/// in which case the caller's request decides what to play.
#[derive(Default)]
pub(super) struct Info {
    pub audio: Option<AudioTrack>,
    pub video: Option<VideoTrack>,
    pub duration: Option<Duration>,
    pub known: bool,
}

/// Local files are probed by ntgcalls, which also says whether it can play
/// them without ffmpeg. Anything else, or a file ntgcalls rejects, goes to
/// ffprobe when `ffprobe` is set.
pub(super) fn inspect(path: &str, ffprobe: bool) -> Info {
    native(path)
        .or_else(|| ffprobe.then(|| external(path)).flatten())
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

fn external(path: &str) -> Option<Info> {
    let child = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height:format=duration",
            "-of",
            "compact=p=0",
            path,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = wait(child)?;
    output
        .status
        .success()
        .then(|| parse(&String::from_utf8_lossy(&output.stdout)))
}

fn parse(text: &str) -> Info {
    let mut info = Info {
        known: true,
        ..Info::default()
    };
    for line in text.lines() {
        let field = |name: &str| {
            line.split('|')
                .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
        };
        let codec = field("codec_name").unwrap_or_default().to_string();
        match field("codec_type") {
            Some("audio") if info.audio.is_none() => {
                info.audio = Some(AudioTrack {
                    codec,
                    native: false,
                });
            }
            Some("video") if info.video.is_none() => {
                let size = |name| field(name).and_then(|v| v.parse().ok()).unwrap_or(0);
                info.video = Some(VideoTrack {
                    codec,
                    width: size("width"),
                    height: size("height"),
                    native: false,
                });
            }
            _ => {}
        }
        if let Some(seconds) = line
            .starts_with("format|")
            .then(|| field("duration"))
            .flatten()
        {
            info.duration = seconds.parse().ok().and_then(duration);
        }
    }
    info
}

fn duration(seconds: f64) -> Option<Duration> {
    (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds))
}

fn wait(mut child: std::process::Child) -> Option<std::process::Output> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if start.elapsed() > PROBE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_compact_output() {
        let info = parse(
            "stream|codec_name=h264|codec_type=video|width=1920|height=1080\n\
             stream|codec_name=opus|codec_type=audio\n\
             stream|codec_name=aac|codec_type=audio\n\
             format|duration=12.5\n",
        );
        let video = info.video.unwrap();
        assert_eq!(
            (video.codec.as_str(), video.width, video.height),
            ("h264", 1920, 1080)
        );
        assert_eq!(info.audio.unwrap().codec, "opus");
        assert_eq!(info.duration, Some(Duration::from_millis(12_500)));
    }

    #[test]
    fn missing_pieces_stay_empty() {
        let info = parse("format|duration=N/A\n");
        assert!(info.audio.is_none() && info.video.is_none() && info.duration.is_none());
        assert!(inspect("/definitely/not/here.mp3", false).audio.is_none());
    }
}
