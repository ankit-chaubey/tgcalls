use tokio::sync::broadcast;

use crate::{ChatId, ConferenceEvent, GroupEvent};

const CAPACITY: usize = 256;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Event {
    Group(GroupEvent),
    Conference(ConferenceEvent),
}

impl From<GroupEvent> for Event {
    fn from(event: GroupEvent) -> Self {
        Self::Group(event)
    }
}

impl From<ConferenceEvent> for Event {
    fn from(event: ConferenceEvent) -> Self {
        Self::Conference(event)
    }
}

pub(crate) type Bus = broadcast::Sender<(ChatId, Event)>;

pub(crate) fn bus() -> Bus {
    broadcast::channel(CAPACITY).0
}

/// Every group and conference event of a [`Calls`](crate::Calls), in order.
/// Get one from [`Calls::events`](crate::Calls::events).
///
/// ```rust,no_run
/// # use tgcalls::{Calls, Event, GroupEvent};
/// # async fn example(calls: Calls) {
/// let mut events = calls.events();
/// while let Some((chat, event)) = events.next().await {
///     if let Event::Group(GroupEvent::StreamEnded(..)) = event {
///         println!("{chat}: track finished");
///     }
/// }
/// # }
/// ```
///
/// Each `Events` sees every event from the moment it was created. One that
/// falls more than 256 events behind skips the oldest ones instead of
/// stalling the calls.
pub struct Events {
    rx: broadcast::Receiver<(ChatId, Event)>,
}

impl Events {
    pub(crate) fn new(bus: &Bus) -> Self {
        Self {
            rx: bus.subscribe(),
        }
    }

    /// The next event, or `None` once the `Calls` and all its calls are gone.
    pub async fn next(&mut self) -> Option<(ChatId, Event)> {
        loop {
            match self.rx.recv().await {
                Ok(item) => return Some(item),
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "event stream fell behind");
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ntgcalls::{StreamDevice, StreamType};

    use super::*;

    fn ended() -> Event {
        GroupEvent::StreamEnded(StreamType::Audio, StreamDevice::Microphone).into()
    }

    #[tokio::test]
    async fn delivers_in_order_to_every_subscriber() {
        let bus = bus();
        let (mut a, mut b) = (Events::new(&bus), Events::new(&bus));
        bus.send((ChatId::from(1), ended())).unwrap();
        bus.send((ChatId::from(2), ended())).unwrap();
        for events in [&mut a, &mut b] {
            assert_eq!(events.next().await.unwrap().0, 1);
            assert_eq!(events.next().await.unwrap().0, 2);
        }
    }

    #[tokio::test]
    async fn a_slow_subscriber_skips_ahead_instead_of_failing() {
        let bus = bus();
        let mut events = Events::new(&bus);
        for id in 0..(CAPACITY as i64 + 10) {
            bus.send((ChatId::from(id), ended())).unwrap();
        }
        let (chat, _) = events.next().await.unwrap();
        assert_eq!(chat, 10);
    }

    #[tokio::test]
    async fn ends_when_the_bus_is_gone() {
        let bus = bus();
        let mut events = Events::new(&bus);
        drop(bus);
        assert!(events.next().await.is_none());
    }
}
