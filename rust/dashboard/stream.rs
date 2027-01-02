//! Opt-in progress on the authenticated chat POST. No event registry, stored
//! questions, or follow-up requests. Existing JSON clients keep their contract.
use super::*;
use hyper::body::{Body, Frame};
use std::{
    convert::Infallible,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::sync::mpsc;

pub(super) const MIME: &str = "application/x-ndjson";

pub(super) struct ChatBody(mpsc::Receiver<Bytes>);

impl Body for ChatBody {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|item| item.map(|bytes| Ok(Frame::data(bytes))))
    }
}

fn line(event: V) -> Bytes {
    Bytes::from(format!("{event}\n"))
}

pub(super) fn start(data: V) -> Reply {
    let (tx, rx) = mpsc::channel(16);
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let events = tx.clone();
        let progress = Arc::new(
            move |phase: &'static str, sources: &[String], draft: &str| {
                // A slow client may skip progress, never stall an agent.
                // Draft prose has no actions and never reaches the approval path.
                let _ = events.try_send(line(json!({"phase":phase, "draft":draft, "sources":sources.iter().take(3).collect::<Vec<_>>(), "ms":start.elapsed().as_millis()})));
            },
        );
        let result = match chat::answer(&data, progress) {
            Ok(answer) => json!({"result":answer, "ms":start.elapsed().as_millis()}),
            Err(error) => json!({"error":error.to_string()}),
        };
        let _ = tx.blocking_send(line(result));
    });
    let mut reply = Reply::dynamic(MIME, vec![]);
    reply.events = Some(ChatBody(rx));
    reply
}
