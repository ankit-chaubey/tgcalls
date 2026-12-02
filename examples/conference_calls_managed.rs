// usage: conference_calls_managed <chat_id> <invitee_user_id> <audio_file>

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ferogram::filters::Dispatcher;
use tgcalls::{incoming_conference_call, Calls, ConferenceEvent, Media, StreamMode};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,ntgcalls=debug")),
        )
        .init();

    let mut args = std::env::args().skip(1);
    let chat_id: i64 = args
        .next()
        .expect("usage: conference_calls_managed <chat_id> <invitee_user_id> <audio_file>")
        .parse()?;
    let invitee: i64 = args.next().expect("missing invitee_user_id").parse()?;
    let path = args.next().expect("missing audio file path");

    let (client, _shutdown) = ferogram::Client::builder()
        .api_id(std::env::var("API_ID")?.parse()?)
        .api_hash(std::env::var("API_HASH")?)
        .session("tgcalls.session")
        .connect()
        .await?;

    let mut stream = client.stream_updates();

    let (joined_tx, mut joined_rx) = tokio::sync::mpsc::channel::<()>(1);
    let already_signaled = Arc::new(AtomicBool::new(false));

    let calls = Calls::new(client);
    let conferences = calls.conference().clone();
    conferences.on_event({
        let already_signaled = already_signaled.clone();
        let joined_tx = joined_tx.clone();
        move |event_chat_id, event| match event {
            ConferenceEvent::FingerprintUpdated(emoji) => {
                println!("[{event_chat_id}] verification emoji: {emoji}");
            }
            ConferenceEvent::StreamEnded(..) => println!("[{event_chat_id}] stream ended"),
            ConferenceEvent::Left => println!("[{event_chat_id}] left the conference"),
            ConferenceEvent::ParticipantsChanged => {
                println!("[{event_chat_id}] participants changed");
                if event_chat_id == chat_id && !already_signaled.swap(true, Ordering::SeqCst) {
                    let _ = joined_tx.try_send(());
                }
            }
            _ => {}
        }
    });

    let mut dp = Dispatcher::new();
    dp.middleware(calls.clone());
    let dispatch = tokio::spawn(async move {
        while let Some(upd) = stream.next().await {
            if let Some(invite) = incoming_conference_call(&upd) {
                println!(
                    "[{}] conference invite (call_id {}, active: {}, missed: {})",
                    invite.chat_id, invite.call_id, invite.active, invite.missed
                );
            }
            dp.dispatch(upd).await;
        }
    });

    println!("starting conference and ringing {invitee}...");
    conferences.create(chat_id, vec![invitee], None).await?;
    println!("conference created, ringing {invitee} - not streaming yet");

    println!("waiting for {invitee} to actually join before streaming (Ctrl+C to give up)...");
    joined_rx.recv().await;
    let media = Media::audio(&path).await;
    conferences
        .set_sources(chat_id, StreamMode::Capture, &media)
        .await?;
    println!("{invitee} joined, now streaming {path}");

    println!("press Enter to hang up.");
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;

    conferences.leave(chat_id).await?;
    dispatch.abort();
    println!("left the conference.");
    Ok(())
}
