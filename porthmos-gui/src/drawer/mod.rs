use std::hash::{Hash, Hasher};

use iced::{
    Subscription,
    futures::{StreamExt, stream},
};
use porthmos_core::{Handover, ShellSize, ShellStream, TerminalId};
pub use porthmos_feature_terminal::drawer::*;
use porthmos_term::{TerminalEvent, Transport};
use tokio::sync::{mpsc, watch};

use crate::app::Message;

pub mod keys;
pub mod pointer;

pub fn into_transport(stream: ShellStream) -> Transport {
    let ShellStream { reader, writer, resize, exit } = stream;
    Transport {
        reader,
        writer,
        resize: Box::new(move |size| resize(ShellSize { columns: size.columns, rows: size.rows })),
        exit,
    }
}

pub fn tab_stream(
    id: TerminalId, redraws: watch::Receiver<u64>, events: mpsc::Receiver<TerminalEvent>,
) -> impl stream::Stream<Item = Message> {
    stream::unfold((Some(redraws), events), move |(mut redraws, mut events)| async move {
        loop {
            let message = tokio::select! {
                Some(changed) = async {
                    match redraws.as_mut() {
                        Some(redraws) => Some(redraws.changed().await),
                        None => None,
                    }
                } => match changed {
                    Ok(()) => Message::TerminalRedrawn,
                    Err(_) => {
                        redraws = None;
                        continue;
                    }
                },
                event = events.recv() => match event {
                    Some(event) => Message::TerminalEventReceived(id, event),
                    None => return None,
                },
            };
            return Some((message, (redraws, events)));
        }
    })
}

struct TabFeed {
    id: TerminalId,
    redraws: watch::Receiver<u64>,
    events: Handover<mpsc::Receiver<TerminalEvent>>,
}

impl Hash for TabFeed {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

pub fn pane_subscription(pane: &TerminalPane) -> Subscription<Message> {
    let Some(session) = &pane.session else {
        return Subscription::none();
    };
    let feed = TabFeed { id: pane.id, redraws: session.redraws(), events: pane.events.clone() };
    Subscription::run_with(feed, |feed| match feed.events.take() {
        Some(events) => tab_stream(feed.id, feed.redraws.clone(), events).boxed(),
        None => stream::empty().boxed(),
    })
}

#[cfg(test)]
mod tests;
