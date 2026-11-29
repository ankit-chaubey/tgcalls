// Media planning against real files and the native ntgcalls library: what is
// read directly, what goes through ffmpeg, and that ntgcalls accepts it.
// Needs ffmpeg and ffprobe, no network or Telegram account.
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use ntgcalls::{Format, MediaDescription, MediaSource, NTgCalls, StreamMode};
use tgcalls::{AudioQuality, Media, VideoQuality};

fn have_ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok()
        && Command::new("ffprobe").arg("-version").output().is_ok()
}

fn make(dir: &str, name: &str, video: bool, codecs: &[&str]) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("tgcalls-{dir}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000",
    ]);
    if video {
        cmd.args(["-f", "lavfi", "-i", "testsrc=size=320x240:rate=15"]);
    }
    let status = cmd
        .args(["-t", "1"])
        .args(codecs)
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg could not make {name}");
    path.to_string_lossy().into_owned()
}

fn shell(cmd: &str) -> Vec<u8> {
    let out = Command::new("sh").args(["-c", cmd]).output().unwrap();
    assert!(
        out.status.success(),
        "{cmd}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn mic(media: &MediaDescription) -> &ntgcalls::AudioDescription {
    media.microphone.as_ref().expect("no audio")
}

fn cam(media: &MediaDescription) -> &ntgcalls::VideoDescription {
    media.camera.as_ref().expect("no video")
}

#[test]
fn files_ntgcalls_reads_never_touch_ffmpeg() {
    if !have_ffmpeg() {
        return;
    }
    for (name, codecs) in [
        ("a.flac", &["-c:a", "flac"][..]),
        ("a.wav", &["-c:a", "pcm_s16le"]),
        ("a.ogg", &["-c:a", "libopus"]),
        ("a.mp3", &["-c:a", "libmp3lame"]),
    ] {
        let path = make("direct", name, false, codecs);
        let media = Media::audio(&path);
        let audio = mic(&media);
        assert_eq!(audio.media_source, MediaSource::File, "{name}");
        assert_eq!(audio.format, Some(Format::Auto), "{name}");
        assert_eq!(audio.input, path);
        assert!(media.camera.is_none());
    }
}

#[test]
fn a_video_file_gives_both_streams_directly() {
    if !have_ffmpeg() {
        return;
    }
    let path = make("av", "a.mkv", true, &["-c:v", "libx264", "-c:a", "libopus"]);
    let media = Media::av(&path, VideoQuality::SD_480);
    assert_eq!(mic(&media).media_source, MediaSource::File);
    let video = cam(&media);
    assert_eq!(
        (video.media_source, video.format),
        (MediaSource::File, Some(Format::Auto))
    );
    assert_eq!((video.width, video.height, video.fps), (854, 480, 30));
}

#[test]
fn audio_only_files_get_no_camera_and_video_only_gets_no_mic() {
    if !have_ffmpeg() {
        return;
    }
    let flac = make("tracks", "a.flac", false, &["-c:a", "flac"]);
    assert!(Media::av(&flac, VideoQuality::HD_720).camera.is_none());
    let mkv = make(
        "tracks",
        "v.mkv",
        true,
        &["-c:v", "libx264", "-c:a", "libopus"],
    );
    let media = Media::video(&mkv, VideoQuality::HD_720);
    assert!(media.microphone.is_none() && media.camera.is_some());
}

#[test]
fn quality_presets_reach_the_descriptions() {
    if !have_ffmpeg() {
        return;
    }
    let path = make("quality", "a.flac", false, &["-c:a", "flac"]);
    let media = Media::file(&path)
        .audio(AudioQuality::VOICE.bitrate(24_000))
        .build();
    let audio = mic(&media);
    assert_eq!(
        (audio.sample_rate, audio.channel_count, audio.bitrate),
        (48_000, 1, Some(24_000))
    );
}

#[test]
fn seeking_and_forcing_use_ffmpeg() {
    if !have_ffmpeg() {
        return;
    }
    let ogg = make("ffmpeg", "a.ogg", false, &["-c:a", "libopus"]);
    let seek = Media::file(&ogg).seek(Duration::from_secs(1)).build();
    let audio = mic(&seek);
    assert_eq!(
        (audio.media_source, audio.format),
        (MediaSource::Shell, Some(Format::Ogg))
    );
    assert!(audio.input.contains("-ss 1.000") && audio.input.contains("-c:a copy"));

    let forced = Media::file(&ogg).ffmpeg().build();
    assert_eq!(mic(&forced).media_source, MediaSource::Shell);

    let decoded = Media::file(&ogg).decode().build();
    let audio = mic(&decoded);
    assert_eq!(audio.format, Some(Format::Pcm));
    assert!(audio.input.contains("-f s16le"));
}

#[test]
fn seeking_a_flac_decodes_and_a_video_is_copied() {
    if !have_ffmpeg() {
        return;
    }
    let flac = make("seek", "a.flac", false, &["-c:a", "flac"]);
    let media = Media::file(&flac).seek(Duration::from_millis(500)).build();
    assert_eq!(mic(&media).format, Some(Format::Pcm));

    let mkv = make(
        "seek",
        "v.mkv",
        true,
        &["-c:v", "libx264", "-c:a", "libopus"],
    );
    let media = Media::file(&mkv).seek(Duration::from_millis(500)).build();
    let video = cam(&media);
    assert_eq!(
        (video.media_source, video.format),
        (MediaSource::Shell, Some(Format::Matroska))
    );
    assert!(video.input.contains("-c:v copy"));
}

#[test]
fn unsupported_video_is_decoded_to_a_fitted_i420_stream() {
    if !have_ffmpeg() {
        return;
    }
    let path = make(
        "mpeg4",
        "m.mkv",
        true,
        &["-c:v", "mpeg4", "-c:a", "libopus"],
    );
    let media = Media::video(&path, VideoQuality::SD_360);
    let video = cam(&media);
    assert_eq!(
        (video.media_source, video.format),
        (MediaSource::Shell, Some(Format::I420))
    );
    assert_eq!((video.width, video.height), (320, 240));
    assert!(video.input.contains("scale=320:240"));
}

#[test]
fn ffmpeg_routes_produce_what_ntgcalls_reads() {
    if !have_ffmpeg() {
        return;
    }
    let path = make(
        "routes",
        "v.mkv",
        true,
        &["-c:v", "libx264", "-c:a", "libopus"],
    );
    let media = Media::file(&path).seek(Duration::from_millis(100)).build();
    assert_eq!(&shell(&mic(&media).input)[..4], b"OggS");
    assert_eq!(&shell(&cam(&media).input)[..4], &[0x1A, 0x45, 0xDF, 0xA3]);

    let raw = Media::file(&path)
        .decode()
        .video(VideoQuality::SD_360)
        .build();
    assert_eq!(shell(&cam(&raw).input).len() % (320 * 240 * 3 / 2), 0);
}

#[test]
fn urls_skip_probing_for_audio() {
    let media = Media::audio("https://example.invalid/a.mp3");
    let audio = mic(&media);
    assert_eq!(
        (audio.media_source, audio.format),
        (MediaSource::Shell, Some(Format::Pcm))
    );
    assert!(audio.input.contains("-reconnect 1"));
}

#[test]
fn raw_files_and_external_sources_say_what_they_are() {
    let pcm = Media::pcm("a.pcm", AudioQuality::VOICE);
    assert_eq!(
        (mic(&pcm).format, mic(&pcm).channel_count),
        (Some(Format::Pcm), 1)
    );
    let yuv = Media::i420("v.yuv", VideoQuality::SD_360);
    assert_eq!(cam(&yuv).format, Some(Format::I420));

    assert_eq!(Media::external_audio(48_000, 1).format, Some(Format::Pcm));
    assert_eq!(Media::external_opus_audio(2).format, Some(Format::Ogg));
    assert_eq!(
        Media::external_video(640, 360, 30).format,
        Some(Format::I420)
    );
    assert_eq!(
        Media::external_encoded_video(640, 360, 30).format,
        Some(Format::Matroska)
    );
    assert!(Media::external_audio(48_000, 1).keep_open);
}

#[test]
fn recordings_pick_the_writer_from_the_extension() {
    let audio = |path: &str| mic(&Media::record_audio(path)).clone();
    for path in ["r.ogg", "r.opus", "r.flac", "r.wav", "r.m4a", "r.mkv"] {
        let a = audio(path);
        assert_eq!(
            (a.media_source, a.format),
            (MediaSource::File, Some(Format::Auto)),
            "{path}"
        );
    }
    for path in ["r.pcm", "r.raw"] {
        let a = audio(path);
        assert_eq!(
            (a.media_source, a.format),
            (MediaSource::File, Some(Format::Pcm)),
            "{path}"
        );
    }
    let mp3 = audio("r.mp3");
    assert_eq!(mp3.media_source, MediaSource::Shell);
    assert!(mp3.input.contains("-i pipe:0") && mp3.input.contains("'r.mp3'"));

    let video = |path: &str| cam(&Media::record_video(path, VideoQuality::HD_720)).clone();
    assert_eq!(video("r.mkv").format, Some(Format::Auto));
    assert_eq!(video("r.webm").media_source, MediaSource::File);
    assert_eq!(video("r.yuv").format, Some(Format::I420));
    assert_eq!(video("r.avi").media_source, MediaSource::Shell);
    assert!(Media::record_screen("r.mkv", VideoQuality::HD_720)
        .screen
        .is_some());
}

#[test]
fn max_delay_and_bitrate_apply() {
    let media = Media::with_max_delay(Media::record_audio("r.ogg"), 2500);
    assert_eq!(mic(&media).max_delay_ms, Some(2500));
    let media = Media::with_audio_bitrate(Media::pcm("a.pcm", AudioQuality::HIGH), 96_000);
    assert_eq!(mic(&media).bitrate, Some(96_000));
}

#[test]
fn media_info_comes_from_ntgcalls() {
    if !have_ffmpeg() {
        return;
    }
    let path = make(
        "info",
        "v.mkv",
        true,
        &["-c:v", "libx264", "-c:a", "libopus"],
    );
    let info = Media::info(&path, StreamMode::Capture).unwrap();
    let video = info.video.unwrap();
    assert!(info.audio.unwrap().supported && video.supported);
    assert_eq!((video.width, video.height), (320, 240));
    assert!(Media::info("/definitely/not/here.mkv", StreamMode::Capture).is_err());
    assert!(Media::info("out.flac", StreamMode::Playback)
        .unwrap()
        .audio
        .is_some());
}

#[tokio::test]
async fn resolve_reports_the_duration() {
    if !have_ffmpeg() {
        return;
    }
    let path = make("resolve", "a.flac", false, &["-c:a", "flac"]);
    let resolved = Media::file(&path).resolve().await;
    let seconds = resolved.duration.expect("duration").as_secs_f64();
    assert!((0.9..1.2).contains(&seconds), "{seconds}");
    assert_eq!(mic(&resolved.media).format, Some(Format::Auto));
}

#[tokio::test]
async fn native_ntgcalls_accepts_every_route() {
    if !have_ffmpeg() {
        return;
    }
    let mkv = make(
        "accept",
        "n.mkv",
        true,
        &["-c:v", "libx264", "-c:a", "libopus"],
    );
    let flac = make("accept", "n.flac", false, &["-c:a", "flac"]);
    let ntg = NTgCalls::new();
    ntg.create_call(79).await.unwrap();

    let both = Media::av(&mkv, VideoQuality::SD_360);
    let direct = MediaDescription {
        microphone: Media::audio(&flac).microphone,
        ..both
    };
    let seeked = Media::file(&mkv).seek(Duration::from_millis(200)).build();
    let decoded = Media::file(&mkv).decode().build();
    for media in [direct, seeked, decoded] {
        ntg.set_stream_sources(79, StreamMode::Capture, &media)
            .await
            .unwrap();
        assert!(!ntg.get_state(79).await.unwrap().video_stopped);
    }

    let external = MediaDescription {
        microphone: Some(Media::external_opus_audio(2)),
        speaker: None,
        camera: Some(Media::external_encoded_video(320, 240, 15)),
        screen: None,
    };
    ntg.set_stream_sources(79, StreamMode::Capture, &external)
        .await
        .unwrap();
}
