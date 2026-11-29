// Plays a file or URL at a chosen quality, and seeks in it.
//
// ntgcalls reads and decodes the file itself (Opus, FLAC, MP3, WAV, AAC,
// Ogg, MP4, Matroska, WebM...), so ffmpeg is not involved. It only runs for
// URLs, for codecs ntgcalls cannot read, and for seeking.
//
// usage: media_calls <chat_id> <file_or_url> [audio quality] [video quality]
//   audio quality: master | studio | high | medium | low | voice
//   video quality: 4k | 2k | 1080 | 720 | 480 | 360
//
// commands while playing:
//   seek <seconds>
//   info          what ntgcalls finds in the file
//   quit
use std::io::BufRead;
use std::time::Duration;

use tgcalls::{AudioQuality, Calls, Media, StreamMode, VideoQuality};

fn audio_quality(name: &str) -> AudioQuality {
    match name {
        "master" => AudioQuality::MASTER,
        "studio" => AudioQuality::STUDIO,
        "medium" => AudioQuality::MEDIUM,
        "low" => AudioQuality::LOW,
        "voice" => AudioQuality::VOICE,
        _ => AudioQuality::HIGH,
    }
}

fn video_quality(name: &str) -> VideoQuality {
    match name {
        "4k" => VideoQuality::UHD_4K,
        "2k" => VideoQuality::QHD_2K,
        "1080" => VideoQuality::FHD_1080,
        "480" => VideoQuality::SD_480,
        "360" => VideoQuality::SD_360,
        _ => VideoQuality::HD_720,
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let mut args = std::env::args().skip(1);
    let chat_id: i64 = args
        .next()
        .expect("usage: media_calls <chat_id> <file_or_url> [audio quality] [video quality]")
        .parse()?;
    let path = args.next().expect("missing file or url");
    let audio = audio_quality(&args.next().unwrap_or_default());
    let video = video_quality(&args.next().unwrap_or_default());

    let (client, shutdown) = ferogram::Client::builder()
        .api_id(std::env::var("API_ID")?.parse()?)
        .api_hash(std::env::var("API_HASH")?)
        .session("tgcalls.session")
        .connect()
        .await?;

    let calls = Calls::new(client);
    calls.on_event(|chat, event| println!("[{chat}] {event:?}"));

    let source = || Media::file(path.as_str()).audio(audio).video(video);
    calls.play(chat_id, source()).await?;
    println!("Playing {path}. Commands: seek <seconds>, info, quit.");

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    while let Some(line) = rx.recv().await {
        let (cmd, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match (cmd, rest.parse::<f64>()) {
            ("quit", _) => break,
            ("seek", Ok(secs)) => {
                let result = calls
                    .seek(chat_id, source(), Duration::from_secs_f64(secs))
                    .await;
                if let Err(e) = result {
                    println!("error: {e}");
                }
            }
            ("info", _) => match Media::info(&path, StreamMode::Capture) {
                Ok(info) => println!("{info:#?}"),
                Err(e) => println!("error: {e}"),
            },
            _ => println!("commands: seek <seconds>, info, quit"),
        }
    }

    calls.leave(chat_id).await?;
    drop(shutdown);
    Ok(())
}
