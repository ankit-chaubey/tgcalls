use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::media::info::{duration, AudioTrack, Info, VideoTrack};

const TIMEOUT: Duration = Duration::from_secs(8);

pub(crate) fn probe(bin: &str, path: &str) -> Option<Info> {
    let child = Command::new(bin)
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

pub(super) fn parse(text: &str) -> Info {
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

fn wait(mut child: std::process::Child) -> Option<std::process::Output> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if start.elapsed() > TIMEOUT => {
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
    }
}
