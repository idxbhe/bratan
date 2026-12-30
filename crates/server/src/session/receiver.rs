use std::time::Instant;

use crossbeam_channel::{Receiver, RecvTimeoutError, Select};

/// A blocking reader for the threads relaying session messages.
///
/// Crossbeam 0.5.17's `recv` can call `thread::yield_now` several times
/// before parking on an empty queue. On Windows a ready input reply can
/// wait milliseconds for the receiver to run again. `Select` checks once
/// and registers for a wakeup. Reuse it across the thread's receive loop.
pub struct SessionReceiver<'a, T> {
    rx: &'a Receiver<T>,
    wait: Select<'a>,
}

impl<'a, T> SessionReceiver<'a, T> {
    pub fn new(rx: &'a Receiver<T>) -> Self {
        let mut wait = Select::new();
        wait.recv(rx);
        Self { rx, wait }
    }

    pub fn recv(&mut self, deadline: Option<Instant>) -> Result<T, RecvTimeoutError> {
        let op = match deadline {
            Some(due) => self
                .wait
                .select_deadline(due)
                .map_err(|_| RecvTimeoutError::Timeout)?,
            None => self.wait.select(),
        };
        op.recv(self.rx).map_err(|_| RecvTimeoutError::Disconnected)
    }
}

impl<T> Iterator for SessionReceiver<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.recv(None).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{bounded, unbounded};

    #[test]
    fn a_timeout_keeps_the_receiver_usable_and_ready_messages_take_precedence() {
        let (tx, rx) = unbounded();
        let mut messages = SessionReceiver::new(&rx);
        let due = Some(Instant::now());
        assert_eq!(messages.recv(due), Err(RecvTimeoutError::Timeout));
        tx.send(1).unwrap();
        assert_eq!(messages.recv(due), Ok(1));
        drop(tx);
        assert_eq!(messages.recv(due), Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn a_closed_writer_queue_drains_in_order_before_the_iterator_ends() {
        let (tx, rx) = bounded(2);
        tx.send(1).unwrap();
        tx.send(2).unwrap();
        drop(tx);
        assert_eq!(SessionReceiver::new(&rx).collect::<Vec<_>>(), [1, 2]);
    }
}
