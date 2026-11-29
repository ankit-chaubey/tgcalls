use std::path::Path;
use std::time::Duration;

use super::quality::AudioQuality;

const RECONNECT: &str =
    "-reconnect 1 -reconnect_at_eof 1 -reconnect_streamed 1 -reconnect_delay_max 2";

/// ntgcalls runs these through a real shell, so a path must never be able to
/// close its quotes.
pub(super) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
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

pub(super) fn pcm(path: &str, offset: Duration, quality: AudioQuality) -> String {
    format!(
        "ffmpeg -v error {} -vn -f s16le -ar {} -ac {} pipe:1",
        input(path, offset),
        quality.sample_rate,
        quality.channels
    )
}

pub(super) fn i420(path: &str, offset: Duration, width: u32, height: u32, fps: u8) -> String {
    format!(
        "ffmpeg -v error {} -an -f rawvideo -pix_fmt yuv420p -vf scale={width}:{height},fps={fps} pipe:1",
        input(path, offset)
    )
}

pub(super) fn ogg_copy(path: &str, offset: Duration) -> String {
    format!(
        "ffmpeg -v error {} -vn -c:a copy -f ogg pipe:1",
        input(path, offset)
    )
}

pub(super) fn matroska_copy(path: &str, offset: Duration) -> String {
    format!(
        "ffmpeg -v error {} -an -c:v copy -f matroska -live 1 pipe:1",
        input(path, offset)
    )
}

pub(super) fn encode_pcm(path: &str, quality: AudioQuality) -> String {
    format!(
        "ffmpeg -v error -f s16le -ar {} -ac {} -i pipe:0 -y {}",
        quality.sample_rate,
        quality.channels,
        quote(path)
    )
}

pub(super) fn encode_i420(path: &str, width: u32, height: u32, fps: u8) -> String {
    format!(
        "ffmpeg -v error -f rawvideo -pix_fmt yuv420p -s {width}x{height} -r {fps} -i pipe:0 -y {}",
        quote(path)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_closes_nothing() {
        assert_eq!(quote("a'b"), r"'a'\''b'");
        assert!(pcm("x$(id)`.mp3", Duration::ZERO, AudioQuality::HIGH).contains("'x$(id)`.mp3'"));
    }

    #[test]
    fn seek_and_reconnect_only_when_needed() {
        let local = pcm("Cargo.toml", Duration::ZERO, AudioQuality::HIGH);
        assert!(!local.contains("-ss") && !local.contains("-reconnect"));
        let remote = pcm(
            "https://x.test/a.mp3",
            Duration::from_millis(2500),
            AudioQuality::VOICE,
        );
        assert!(remote.contains("-ss 2.500") && remote.contains("-reconnect 1"));
        assert!(remote.contains("-ar 48000 -ac 1"));
    }
}
