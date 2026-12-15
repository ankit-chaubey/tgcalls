# Migrating from 0.4.0-beta3 to 0.4.0

This covers everything that changed since `0.4.0-beta3`, the last beta before the stable `0.4.0`. Most of it is renames, and the compiler will point at each one.

You need ntgcalls `4.0.0-rc01`. tgcalls pins it, so `cargo update` is enough.

## Playing media

`play` takes a `Source` now. A string or path still works, so the common case is unchanged:

```rust
calls.play(chat_id, "song.flac").await?;
```

`play_passthrough`, `seek_passthrough` and `play_stream` are gone. ntgcalls reads and decodes most files by itself, and tgcalls only starts ffmpeg when it has to (URLs, seeking, codecs ntgcalls cannot read). You no longer pick the route. If you want to force one, `Source` has `.ffmpeg()` and `.decode()`.

| Before | Now |
|---|---|
| `Media::audio(path)` | `Media::audio(path).await` |
| `Media::audio_at(path, offset)` | `Media::file(path).audio_only().seek(offset)` |
| `Media::audio_raw(path)` | `Media::pcm(path, AudioQuality::HIGH)` |
| `Media::video(path, w, h, fps)` | `Media::video(path, VideoQuality::new(w, h, fps)).await` |
| `Media::video_at(..)` | `Media::file(path).video(q).video_only().seek(offset)` |
| `Media::av(path, w, h, fps)` | `Media::av(path, VideoQuality::new(w, h, fps)).await` |
| `Media::video_raw(..)` | `Media::i420(path, quality)` |
| `Media::audio_passthrough`, `audio_ogg`, `video_passthrough`, `video_matroska`, `av_passthrough` | removed, picked automatically |

`Media::audio`, `video`, `av`, `record_audio`, `record_video`, `record_screen` and `Source::build` are `async` now, because they ask ntgcalls what is inside the file first. `Media::file(path)...build().await` and `calls.play` work the same way.

Quality is a preset now: `AudioQuality::{MASTER, STUDIO, HIGH, MEDIUM, LOW, VOICE}` and `VideoQuality::{UHD_4K, QHD_2K, FHD_1080, HD_720, SD_480, SD_360}`. `new` builds a custom one.

## Media is a value type

`Media::audio`, `video`, `av`, `pcm`, `i420`, `screen` and the `record_*` functions return a `Media`. It reads like ntgcalls' `MediaDescription` (the fields are there through `Deref`), and everything that took a `MediaDescription` accepts a `Media`. For the raw struct, call `into_raw()`.

| Before | Now |
|---|---|
| `Media::screen(w, h, fps)` | `Media::screen(VideoQuality::new(w, h, fps)).into_screen()` for `set_screen`, or pass the `Media` to `play_media` |
| `Media::microphone(&d)` | `Media::device().mic(&d).build()` |
| `Media::speaker(&d)` | `Media::device().speaker(&d).build()` |
| `Media::camera(&d, w, h, fps)` | `Media::device().camera(&d, quality).build()` |
| `Media::external_audio(rate, ch)` | `Media::external().audio(rate, ch).build()` |
| `Media::external_opus_audio(ch)` | `Media::external().opus_audio(ch).build()` |
| `Media::external_video(w, h, fps)` | `Media::external().video(w, h, fps).build()` |
| `Media::external_encoded_video(w, h, fps)` | `Media::external().encoded_video(w, h, fps).build()` |
| `Media::with_audio_bitrate(m, bps)` | `m.bitrate(bps)` |
| `Media::with_max_delay(m, ms)` | `m.max_delay(ms)` |
| `Media::record_audio_ogg`, `_matroska`, `_raw` | `Media::record_audio(path).await`, the format follows the extension |

For single slots, `into_microphone()`, `into_camera()` and `into_screen()` give the `Option<..Description>` that `set_audio`, `set_video` and `set_screen` take.

## Calls

| Before | Now |
|---|---|
| `Calls::with_concurrency_limit(client, n)` | `Calls::builder(client).max_concurrent(n).build()` |
| `chat_id: i64` everywhere | `impl Into<ChatId>`, so an `i64` still works |
| handlers get `i64` | handlers get `ChatId` (it prints like the number and compares with `i64`) |
| `Calls::chats()` returns `Vec<i64>` | `Vec<ChatId>` |
| `Calls::shutdown()` returns `(i64, ..)` | `(ChatId, ..)`, and it now leaves conferences too |

`ChatId::get()` or `i64::from(id)` gives the number back.

The builder also takes `.audio(q)` and `.video(q)` (defaults for any source that did not pick its own) and `.ffmpeg(path)` and `.ffprobe(path)` if the programs are not on `PATH`.

## Events

`CallEvent` is now `GroupEvent`. A deprecated `CallEvent` alias keeps old code compiling.

New: `calls.events()` returns a stream of `(ChatId, Event)` where `Event` is `Group(GroupEvent)` or `Conference(ConferenceEvent)`. The `on_event` closures still work and see the same events.

## Conferences and P2P

`ConferenceCalls::new` and `with_concurrency_limit` are no longer public. Take the manager from `Calls`:

```rust
let calls = Calls::new(client);
let conferences = calls.conference().clone();
dp.middleware(calls.clone());
```

Registering `Calls` as middleware routes conference updates too, so you do not register `ConferenceCalls` separately. One to one calls start from `calls.p2p(user_id)`, which returns a `P2PCall` you drive as before.

New in conferences: auto rejoin after an E2E failure, stale participant cleanup, `rejoin()`, `remove(user_ids, only_left)`, and the events `KeyHolders`, `StaleRemoved` and `Rejoined`. The first two are always on.

## Building a `VideoDescription` by hand

ntgcalls added four fields to it: `decoder`, `encoder`, `hdr` and `adaptive_fps`. All four are `Option`s, and `None` leaves the choice to ntgcalls, which is the old behaviour. If you go through `Media` or `Source`, there is nothing to do, and `Source::acceleration` sets them for you.

The same release made `RTCServer`'s `username`, `password` and `peer_tag` optional. That only matters if you build an `RTCServer` yourself for `P2PCall`.

## Inside the crate

Only matters if you read the source. Telegram RPC lives in `mtproto/`, ffmpeg in `ffmpeg/`, and each call type has its own folder (`group/`, `conference/`, `p2p/`). Public paths did not change, everything is still exported from the crate root.
