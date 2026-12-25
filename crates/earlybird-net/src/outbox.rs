//! What waits to be sent to one person. Someone who reads slowly, or not at all, cannot make us keep ever more for them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use iroh::endpoint::Connection;
use tokio::sync::mpsc;

use crate::wire::Frame;

/// No more history or letters are added to this many bytes. They are asked for again later.
const FULL: usize = 32 * 1024 * 1024;
/// With this many waiting, someone who asks for history is still being sent what they asked for before.
const BUSY: usize = 4 * 1024 * 1024;
/// Whoever leaves this much waiting is cut off. They start afresh when they come back.
const TOO_FULL: usize = 2 * FULL;

pub(crate) struct Outbox {
    frames: mpsc::UnboundedSender<Frame>,
    waiting: Arc<AtomicUsize>,
    connection: Option<Connection>,
}

pub(crate) struct Queue {
    frames: mpsc::UnboundedReceiver<Frame>,
    waiting: Arc<AtomicUsize>,
    /// The size of the last one that was taken, which is on its way.
    taken: usize,
}

impl Outbox {
    pub fn new(connection: Option<Connection>) -> (Self, Queue) {
        let (sender, frames) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        (Self { frames: sender, waiting: waiting.clone(), connection }, Queue { frames, waiting, taken: 0 })
    }

    pub fn has_room(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) < FULL
    }

    pub fn is_busy(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) > BUSY
    }

    pub fn send(&self, frame: Frame) {
        let size = frame.size();
        if self.waiting.fetch_add(size, Ordering::Relaxed) + size > TOO_FULL {
            if let Some(connection) = &self.connection {
                connection.close(0u32.into(), b"too slow");
            }
            return;
        }
        let _ = self.frames.send(frame);
    }
}

impl Queue {
    /// The next one. By asking for it, the one before counts as sent.
    pub async fn next(&mut self) -> Option<Frame> {
        self.waiting.fetch_sub(std::mem::take(&mut self.taken), Ordering::Relaxed);
        let frame = self.frames.recv().await?;
        self.taken = frame.size();
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use earlybird_core::SignedEvent;

    use super::*;

    fn heavy() -> Frame {
        let event = SignedEvent { bytes: vec![0; 1024 * 1024], sig: vec![0; 64] };
        Frame::Events { server: [0; 32], events: vec![event] }
    }

    #[test]
    fn what_waits_for_someone_has_an_end() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        runtime.block_on(async {
            let (outbox, mut queue) = Outbox::new(None);
            let mut sent = 0;
            while outbox.has_room() {
                outbox.send(heavy());
                sent += 1;
            }
            assert!((30..=33).contains(&sent), "{sent} MB");
            // What must not be left out still goes, for a while.
            (0..100).for_each(|_| outbox.send(heavy()));
            let mut arrived = 0;
            while let Ok(Some(_)) = tokio::time::timeout(std::time::Duration::ZERO, queue.next()).await {
                arrived += 1;
            }
            assert!((60..=64).contains(&arrived), "{arrived} MB");
        });
    }

    #[test]
    fn there_is_room_again_once_it_has_been_sent() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        runtime.block_on(async {
            let (outbox, mut queue) = Outbox::new(None);
            while outbox.has_room() {
                outbox.send(heavy());
            }
            queue.next().await.unwrap();
            assert!(!outbox.has_room(), "it is only on its way");
            queue.next().await.unwrap();
            assert!(outbox.has_room());
        });
    }
}
