//! Messages on their way to one connection. Edits keep their order, a newer picture of a
//! person replaces the older one, and file parts only use the time that is left.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::message::{Checksum, MAX_FILE_COUNT};

/// Encoded message, shared between the connections of a room.
pub type Encoded = Arc<Vec<u8>>;

/// Next thing to send.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// Complete message.
    Message(Encoded),
    /// One window of a file.
    File(Checksum, u64),
    /// Nothing will follow.
    Closed,
}

#[derive(Default)]
struct State {
    messages: VecDeque<Encoded>,
    bytes: usize,
    latest: BTreeMap<Uuid, Encoded>,
    files: VecDeque<(Checksum, u64)>,
    closed: bool,
}

/// Queue of one connection. Nothing in here waits for the network.
#[derive(Default)]
pub struct Outbox {
    state: Mutex<State>,
    ready: Notify,
}

/// Requests for file parts that can wait at once.
const MAX_FILE_REQUESTS: usize = 2 * MAX_FILE_COUNT;

impl Outbox {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Add a message that must arrive. Returns the bytes waiting for this connection.
    pub fn push(&self, message: Encoded) -> usize {
        let mut state = self.state();
        if state.closed {
            return state.bytes;
        }
        state.bytes += message.len();
        state.messages.push_back(message);
        let bytes = state.bytes;
        drop(state);
        self.ready.notify_one();
        bytes
    }

    /// Replace the unsent picture of a person.
    pub fn replace(&self, person: Uuid, message: Encoded) {
        let mut state = self.state();
        if !state.closed {
            state.latest.insert(person, message);
        }
        drop(state);
        self.ready.notify_one();
    }

    /// Drop the unsent picture of a person who left.
    pub fn forget(&self, person: Uuid) {
        self.state().latest.remove(&person);
    }

    /// Queue one window of a file. Too many requests at once are ignored.
    pub fn file(&self, digest: Checksum, offset: u64) {
        let mut state = self.state();
        if !state.closed
            && state.files.len() < MAX_FILE_REQUESTS
            && !state.files.contains(&(digest, offset))
        {
            state.files.push_back((digest, offset));
        }
        drop(state);
        self.ready.notify_one();
    }

    /// Send what is waiting, then end.
    pub fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.latest.clear();
        state.files.clear();
        drop(state);
        self.ready.notify_one();
    }

    fn pop(&self) -> Option<Next> {
        let mut state = self.state();
        if let Some(message) = state.messages.pop_front() {
            state.bytes -= message.len();
            return Some(Next::Message(message));
        }
        if state.closed {
            return Some(Next::Closed);
        }
        if let Some((_, message)) = state.latest.pop_first() {
            return Some(Next::Message(message));
        }
        let (digest, offset) = state.files.pop_front()?;
        Some(Next::File(digest, offset))
    }

    /// Wait for something to send. Only one task may wait.
    pub async fn next(&self) -> Next {
        loop {
            if let Some(next) = self.pop() {
                return next;
            }
            self.ready.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_go_first_and_only_the_newest_picture_is_sent() {
        let outbox = Outbox::default();
        let say = |text: &str| Arc::new(text.as_bytes().to_vec());
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        outbox.file([1; 32], 0);
        outbox.file([1; 32], 0);
        outbox.replace(a, say("a1"));
        outbox.replace(b, say("b1"));
        outbox.replace(a, say("a2"));
        outbox.forget(b);
        assert_eq!(outbox.push(say("edit 1")), 6);
        assert_eq!(outbox.push(say("edit 2")), 12);
        let next = || outbox.pop();
        assert_eq!(next(), Some(Next::Message(say("edit 1"))));
        assert_eq!(next(), Some(Next::Message(say("edit 2"))));
        assert_eq!(next(), Some(Next::Message(say("a2"))));
        assert_eq!(next(), Some(Next::File([1; 32], 0)));
        assert_eq!(next(), None);
        // The last words still arrive, everything after them is dropped.
        outbox.push(say("bye"));
        outbox.replace(a, say("a3"));
        outbox.close();
        outbox.push(say("late"));
        assert_eq!(next(), Some(Next::Message(say("bye"))));
        assert_eq!(next(), Some(Next::Closed));
    }

    #[test]
    fn parts_of_all_files_of_a_room_can_wait_at_once() {
        let outbox = Outbox::default();
        let name = |n: usize| {
            let mut name = [0; 32];
            name[..8].copy_from_slice(&(n as u64).to_be_bytes());
            name
        };
        (0..MAX_FILE_COUNT).for_each(|n| outbox.file(name(n), 0));
        for n in 0..MAX_FILE_COUNT {
            assert_eq!(outbox.pop(), Some(Next::File(name(n), 0)));
        }
        assert_eq!(outbox.pop(), None);
        // Someone who asks without end does not fill the memory.
        (0..10_000).for_each(|n| outbox.file(name(n), 0));
        let waiting = std::iter::from_fn(|| outbox.pop()).count();
        assert_eq!(waiting, MAX_FILE_REQUESTS);
    }
}
