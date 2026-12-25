<img src="https://raw.githubusercontent.com/ankit-chaubey/tgcalls/main/.github/images/tgcalls.png" alt="tgcalls logo" />

<p align="center">
    <b>An Elegant Rust Framework For Telegram Voice And Video Calls.</b>
    <br>
    <sub>Powered by <a href="https://github.com/pytgcalls/ntgcalls">ntgcalls</a> and <a href="https://github.com/ankit-chaubey/ferogram">ferogram</a>.</sub>
    <br><br>
    <a href="https://github.com/ankit-chaubey/tgcalls/tree/main/examples">
        Examples
    </a>
    •
    <a href="https://docs.rs/tgcalls">
        Documentation
    </a>
    •
    <a href="https://crates.io/crates/tgcalls">
        Crates.io
    </a>
    •
    <a href="https://github.com/ankit-chaubey/ferogram">
        Ferogram
    </a>
</p>

# TgCalls [![Crates.io](https://img.shields.io/crates/v/tgcalls.svg?logo=rust&logoColor=%23959DA5&label=crates.io&labelColor=%23282f37&color=%23e5710a)](https://crates.io/crates/tgcalls) [![Downloads](https://img.shields.io/crates/d/tgcalls?logoColor=%23959DA5&labelColor=%23282f37&color=%2328A745)](https://crates.io/crates/tgcalls)

> **TgCalls** brings **voice** and **video** calling to Telegram clients written in Rust.

It bridges Telegram's calling stack with a clean Rust API, making it easy to **stream media**, join voice chats, and integrate voice and video calling into your Telegram application.

Whether you're building a [music bot](https://github.com/ankit-chaubey/RustyMusic), a voice assistant, or any application that needs to participate in Telegram calls, **TgCalls** gets you there with a simple and ergonomic API.

## Getting Started

Add `tgcalls` to your `Cargo.toml`:

```toml
[dependencies]
tgcalls = "=0.4.0-rc3"
```

- **FFmpeg** [Optional] on your `PATH`, only for URLs, codecs ntgcalls can't read, seeking, and recording to formats like `.mp3`. 


## Examples

To try the examples:

```bash
git clone https://github.com/ankit-chaubey/tgcalls.git
cd tgcalls

export API_ID=123456
export API_HASH=your_api_hash_here

cargo run --example group_audio_call -- -1001234567890 /path/to/song.opus
```

On the first run, you'll be asked to sign in with your phone number and login code. Your session is then saved locally, so you only need to authenticate once.

<p align="center">
    <img src="https://raw.githubusercontent.com/ankit-chaubey/tgcalls/main/.github/images/banner.png" alt="tgcalls banner" />
</p>

## Features

- Group voice and video chats
- Direct peer-to-peer calls
- Real-time audio/video streaming
- Media playback, seeking and volume control
- Microphone and camera input
- Screen sharing
- Call recording
- Participant and session management
- Concurrent call handling
- Asynchronous event-driven API
- FFmpeg-based media processing

## Let's Stream

Joining a group call and streaming media takes just a few lines:

```rust
let calls = Calls::new(client);
calls.play(chat_id, "song.mp3").await?;
```
 - [Simple Calls](https://github.com/ankit-chaubey/tgcalls/blob/main/examples/simple_calls.rs)

Behind the scenes, **TgCalls** handles everything required to get your media into the call. All you need to provide is the client, the chat, and the media you want to play.

## Configuration and Media Sources

Configure call settings through the builder API and subscribe to events through a single asynchronous stream:

```rust
let calls = Calls::builder(client)
    .max_concurrent(50)
    .audio(AudioQuality::HIGH)
    .video(VideoQuality::HD_720)
    .build();

let mut events = calls.events();
while let Some((chat, event)) = events.next().await {
    println!("{chat}: {event:?}");
}
```

`Media::file` provides fine-grained control over media sources, including quality, track selection, seeking, and FFmpeg processing.

```rust
let source = Media::file("clip.mkv")
    .video(VideoQuality::FHD_1080)
    .seek(Duration::from_secs(90));
calls.play(chat_id, source).await?;
```

Encrypted [conference calls](https://github.com/ankit-chaubey/tgcalls/blob/main/examples/conference_calls.rs) live on the same manager, `calls.conference()`, and one-to-one calls start from `calls.p2p(user_id)`. Upgrading from `0.3.0`, `0.4.0-beta3` or `0.4.0-beta4`? See [MIGRATION.md](MIGRATION.md).

## Peer-to-Peer and Conference Calls

TgCalls supports end-to-end encrypted one-to-one calls and encrypted conference calls.

- [P2P Audio Call](https://github.com/ankit-chaubey/tgcalls/blob/main/examples/p2p_audio_call.rs)
- [Conference Calls](https://github.com/ankit-chaubey/tgcalls/blob/main/examples/conference_calls.rs)
- [Group Screen Sharing](https://github.com/ankit-chaubey/tgcalls/blob/main/examples/group_screen_share.rs)

Video calls and screen sharing are available through `Media::video`, `Media::av`, and `Media::screen`.

## Projects Built with TgCalls

### [RustyMusic](https://github.com/ankit-chaubey/RustyMusic)

A Rust-based Telegram music bot powered by TgCalls and Ferogram, featuring voice chat playback, playlists, radio streaming, and queue management.

Try it using the [pre-built binaries](https://github.com/ankit-chaubey/RustyMusic/releases) or explore the [source code](https://github.com/ankit-chaubey/RustyMusic).

## Credits

TgCalls wouldn't exist without these projects and the people behind them.

* <b><a href="https://github.com/ankit-chaubey">@ankit-chaubey</a>
    * For [TgCalls](https://github.com/ankit-chaubey/tgcalls) and [Ferogram](https://github.com/ankit-chaubey/ferogram)

* <b><a href="https://github.com/Laky-64">@Laky-64</a> for [NTgCalls](https://github.com/pytgcalls/ntgcalls)

## License

Licensed under either the [MIT License](https://github.com/ankit-chaubey/tgcalls/blob/main/LICENSE-MIT) or the [Apache License 2.0](https://github.com/ankit-chaubey/tgcalls/blob/main/LICENSE-APACHE), at your option.
