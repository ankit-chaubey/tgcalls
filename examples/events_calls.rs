// Settings through the builder, and every call event through one stream.
// The same events also reach `on_event` closures if you prefer those.
//
// usage: events_calls <chat_id> <file>
use tgcalls::{AudioQuality, Calls, Event, GroupEvent};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let chat_id: i64 = args
        .next()
        .expect("usage: events_calls <chat_id> <file>")
        .parse()?;
    let path = args.next().expect("missing audio file path");

    let api_id: i32 = std::env::var("API_ID")?.parse()?;
    let api_hash = std::env::var("API_HASH")?;
    let (client, shutdown) =
        ferogram::Client::quick_connect("tgcalls.session", api_id, &api_hash).await?;

    let calls = Calls::builder(client)
        .max_concurrent(10)
        .audio(AudioQuality::HIGH)
        .build();

    let mut events = calls.events();
    tokio::spawn(async move {
        while let Some((chat, event)) = events.next().await {
            match event {
                Event::Group(GroupEvent::StreamEnded(..)) => println!("{chat}: track finished"),
                other => println!("{chat}: {other:?}"),
            }
        }
    });

    calls.play(chat_id, path).await?;

    println!("Playing. Press Ctrl+C to stop.");
    tokio::signal::ctrl_c().await?;

    calls.shutdown().await;
    drop(shutdown);
    Ok(())
}
