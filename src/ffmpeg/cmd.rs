use std::path::Path;
use std::time::Duration;

use crate::media::AudioQuality;

const RECONNECT: &str =
    "-reconnect 1 -reconnect_at_eof 1 -reconnect_streamed 1 -reconnect_delay_max 2";

/// ntgcalls runs these through a real shell, so a path must never be able to
/// close its quotes.
pub(crate) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn program(bin: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./-+".contains(c);
    if bin.chars().all(plain) {
        bin.to_string()
    } else {
        quote(bin)
    }
}

fn input(path: &str, offset: Duration) -> String {
    let mut parts = Vec::new();
    if !offset.is_zero() {
        parts.push(format!("-ss {:.3}", offset.as_secs_f64()));
    }
    if !Path::new(path).exists() {
        parts.push(RECONNECT.to_string());
    }
    parts.push(format!("-i {}", quote(path)));
    parts.join(" ")
}

pub(crate) fn pcm(bin: &str, path: &str, offset: Duration, quality: AudioQuality) -> String {
    format!(
        "{} -v error {} -vn -f s16le -ar {} -ac {} pipe:1",
        program(bin),
        input(path, offset),
        quality.sample_rate,
        quality.channels
    )
}

pub(crate) fn i420(
    bin: &str,
    path: &str,
    offset: Duration,
    width: u32,
    height: u32,
    fps: u8,
) -> String {
    format!(
        "{} -v error {} -an -f rawvideo -pix_fmt yuv420p -vf scale={width}:{height},fps={fps} pipe:1",
        program(bin),
        input(path, offset)
    )
}

pub(crate) fn ogg_copy(bin: &str, path: &str, offset: Duration) -> String {
    format!(
        "{} -v error {} -vn -c:a copy -f ogg pipe:1",
        program(bin),
        input(path, offset)
    )
}

pub(crate) fn matroska_copy(bin: &str, path: &str, offset: Duration) -> String {
    format!(
        "{} -v error {} -an -c:v copy -f matroska -live 1 pipe:1",
        program(bin),
        input(path, offset)
    )
}

pub(crate) fn encode_pcm(bin: &str, path: &str, quality: AudioQuality) -> String {
    format!(
        "{} -v error -f s16le -ar {} -ac {} -i pipe:0 -y {}",
        program(bin),
        quality.sample_rate,
        quality.channels,
        quote(path)
    )
}

pub(crate) fn encode_i420(bin: &str, path: &str, width: u32, height: u32, fps: u8) -> String {
    format!(
        "{} -v error -f rawvideo -pix_fmt yuv420p -s {width}x{height} -r {fps} -i pipe:0 -y {}",
        program(bin),
        quote(path)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_closes_nothing() {
        assert_eq!(quote("a'b"), r"'a'\''b'");
        assert!(
            pcm("ffmpeg", "x$(id)`.mp3", Duration::ZERO, AudioQuality::HIGH)
                .contains("'x$(id)`.mp3'")
        );
    }

    #[test]
    fn seek_and_reconnect_only_when_needed() {
        let local = pcm("ffmpeg", "Cargo.toml", Duration::ZERO, AudioQuality::HIGH);
        assert!(!local.contains("-ss") && !local.contains("-reconnect"));
        let remote = pcm(
            "ffmpeg",
            "https://x.test/a.mp3",
            Duration::from_millis(2500),
            AudioQuality::VOICE,
        );
        assert!(remote.contains("-ss 2.500") && remote.contains("-reconnect 1"));
        assert!(remote.contains("-ar 48000 -ac 1"));
    }

    #[test]
    fn custom_binary_is_quoted_only_when_needed() {
        let plain = pcm(
            "/opt/ff/bin/ffmpeg",
            "a.mp3",
            Duration::ZERO,
            AudioQuality::HIGH,
        );
        assert!(plain.starts_with("/opt/ff/bin/ffmpeg -v error"));
        let spaced = pcm(
            "/my tools/ffmpeg",
            "a.mp3",
            Duration::ZERO,
            AudioQuality::HIGH,
        );
        assert!(spaced.starts_with("'/my tools/ffmpeg' -v error"));
    }
}
