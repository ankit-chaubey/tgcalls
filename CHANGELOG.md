# Changelog

## 0.4.0-rc3

Same API as `0.4.0-rc2`, nothing to change on your side. Needs ntgcalls `4.0.0-rc04`.

### Fixed

- A crash when the audio format changes in the middle of a file.
- A volume spike at the start of re-encoded audio.
- ntgcalls keeps its logger registered when the last instance is closed.
- The ntgcalls Rust crate links the system libraries it was missing on macOS and Windows.

### Changed

- Streamed group calls report the number of speakers.

## 0.4.0-rc2

Same API as `0.4.0-rc1`, nothing to change on your side. Needs ntgcalls `4.0.0-rc02`.

### Changed

- ntgcalls probes the bandwidth before the first video frame and starts its estimate at 1 Mbps, drops frames at an even cadence when the encoder can't keep up, keeps the requested resolution when it re-encodes a passthrough video, and encodes the OpenH264 simulcast layers in parallel.
- ntgcalls moved to WebRTC M159 and OpenH264 2.7.1, and copies media less while reading it.

### Fixed

- Opus passthrough audio catches up again after a mute.
- Simulcast layers stay proportional when a video is re-encoded at a lower resolution, and each frame is counted once in the video report.

## 0.4.0-rc1

Everything since `0.4.0-beta4`. Needs ntgcalls `4.0.0-rc01`. See [MIGRATION.md](MIGRATION.md) for the renames.

### Added

- `Calls::builder` with `max_concurrent`, default `audio` and `video` quality, and `ffmpeg` and `ffprobe` paths.
- `calls.events()`, one stream of group and conference events.
- `calls.conference()` and `calls.p2p(user_id)`, so everything starts from `Calls`.
- `ChatId`, accepted anywhere a chat id was taken.
- `AudioQuality` and `VideoQuality` presets, and `Source` for full control over one file or URL.
- `Media::device()` and `Media::external()` builders.
- Conferences: auto rejoin after an E2E failure, stale participant cleanup, `rejoin`, `remove`, and the `KeyHolders`, `StaleRemoved` and `Rejoined` events.
- `examples/events_calls.rs` and `examples/media_calls.rs`.
- `Media::info(path, mode)`, an async look at what ntgcalls finds in a file or would record to a path.
- H.265 files play directly, and ffmpeg copies H.265 untouched when it has to (seek, URL). Needs ntgcalls `4.0.0-beta06`.
- `P2PCall::custom_parameters`, a JSON string passed to ntgcalls on connect, such as SCTP timer overrides.
- Group calls now send H.264 and AV1 files straight through as well (only VP8 before), and hardware decoders and encoders cover AV1, VP8 and VP9. All of it is inside ntgcalls, so there is nothing to change. Needs ntgcalls `4.0.0-beta07`.
- `Acceleration` and `Source::acceleration`, to pick the GPU that decodes and re-encodes one video, force software, choose how HDR is mapped, and turn off the adaptive frame rate. `Acceleration::gpus()` lists the GPUs and the codecs each one handles. `HdrMapping` and `GpuInfo` are re-exported.
- ntgcalls `4.0.0-beta08` re-encodes video in real time, follows the call bandwidth by default, tone maps HDR on the GPU, and reads containers ahead on its own thread. Nothing to change for this either. Needs ntgcalls `4.0.0-beta08`.

### Changed

- ntgcalls reads and decodes most files itself. ffmpeg only runs for URLs, seeking, codecs ntgcalls cannot read, and recording to formats like `.mp3`.
- `Media` is a value type that derefs to ntgcalls' `MediaDescription`.
- `CallEvent` is now `GroupEvent` (the old name stays as a deprecated alias).
- Event handlers and `chats()` use `ChatId`.
- ntgcalls `4.0.0-beta05` made `get_media_info` async, so everything that looks inside a file is async too: `Source::build`, `Media::audio`, `video`, `av`, `record_audio`, `record_video` and `record_screen`.
- Raw Telegram updates are classified in one place, `mtproto/updates.rs`.
- The source is split into `mtproto/`, `ffmpeg/`, `media/`, `group/`, `conference/`, `p2p/` and `calls/`.

### Removed

- `play_passthrough`, `seek_passthrough`, `play_stream` and the passthrough, ogg, matroska and raw `Media` constructors.
- `Calls::with_concurrency_limit`, and the public `ConferenceCalls::new`.
