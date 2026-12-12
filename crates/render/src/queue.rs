//! A fixed-size queue between threads that never blocks its sender: when full, the oldest item
//! is dropped and counted. A wake rouses a waiter without taking an item's place.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Made once with its whole capacity; nothing is allocated after.
pub struct Queue<T> {
    inner: Mutex<Inner<T>>,
    ready: Condvar,
}

struct Inner<T> {
    items: VecDeque<T>,
    cap: usize,
    dropped: u32,
    deepest: usize,
    woken: bool,
}

impl<T> Queue<T> {
    pub fn new(cap: usize) -> Self {
        Queue {
            inner: Mutex::new(Inner {
                items: VecDeque::with_capacity(cap),
                cap,
                dropped: 0,
                deepest: 0,
                woken: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds `item`; when full, the oldest goes first, and the drops so far are returned.
    pub fn push(&self, item: T) -> Option<u32> {
        let mut q = self.lock();
        let dropped = (q.items.len() == q.cap).then(|| {
            q.items.pop_front();
            q.dropped += 1;
            q.dropped
        });
        q.items.push_back(item);
        q.deepest = q.deepest.max(q.items.len());
        drop(q);
        self.ready.notify_one();
        dropped
    }

    /// The oldest item, if any.
    pub fn pop(&self) -> Option<T> {
        self.lock().items.pop_front()
    }

    /// Rouses a waiter, or the next wait, without adding an item or dropping one.
    pub fn wake(&self) {
        self.lock().woken = true;
        self.ready.notify_one();
    }

    /// The oldest item, waiting up to `timeout` for one or a wake; `None` for a wake or the
    /// timeout. A wake is spent by the wait it ends or the next that returns.
    pub fn pop_wait(&self, timeout: Duration) -> Option<T> {
        let q = self.lock();
        let (mut q, _) = self
            .ready
            .wait_timeout_while(q, timeout, |q| q.items.is_empty() && !q.woken)
            .unwrap_or_else(|e| e.into_inner());
        q.woken = false;
        q.items.pop_front()
    }

    /// Items dropped, and the most that waited at once.
    pub fn stats(&self) -> (u32, usize) {
        let q = self.lock();
        (q.dropped, q.deepest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_queue_drops_the_oldest_and_counts_it() {
        let q = Queue::new(3);
        for n in 1..=3 {
            assert_eq!(q.push(n), None);
        }
        assert_eq!(q.push(4), Some(1));
        assert_eq!(q.push(5), Some(2));
        assert_eq!(
            [q.pop(), q.pop(), q.pop(), q.pop()],
            [Some(3), Some(4), Some(5), None]
        );
        assert_eq!(q.stats(), (2, 3));
    }

    #[test]
    fn waiting_gives_up_when_nothing_comes() {
        let q = Queue::<u8>::new(1);
        assert_eq!(q.pop_wait(Duration::from_millis(5)), None);
        q.push(7);
        assert_eq!(q.pop_wait(Duration::from_millis(5)), Some(7));
    }

    #[test]
    fn a_push_wakes_a_waiter() {
        let q = std::sync::Arc::new(Queue::new(2));
        let waiter = {
            let q = q.clone();
            std::thread::spawn(move || q.pop_wait(Duration::from_secs(5)))
        };
        std::thread::sleep(Duration::from_millis(20));
        q.push(9);
        assert_eq!(waiter.join().unwrap(), Some(9));
    }

    #[test]
    fn a_wake_takes_no_slot_and_ends_a_wait() {
        let q = Queue::new(3);
        for n in 1..=3 {
            q.push(n);
        }
        q.wake();
        assert_eq!(q.stats(), (0, 3));
        assert_eq!([q.pop(), q.pop(), q.pop()], [Some(1), Some(2), Some(3)]);
        // The wake is still waiting, so this returns at once, not after the timeout.
        let start = std::time::Instant::now();
        assert_eq!(q.pop_wait(Duration::from_secs(5)), None);
        assert!(start.elapsed() < Duration::from_secs(1));
        // And it is spent.
        assert_eq!(q.pop_wait(Duration::from_millis(5)), None);
    }

    #[test]
    fn a_wake_rouses_a_waiter() {
        let q = std::sync::Arc::new(Queue::<u8>::new(2));
        let waiter = {
            let q = q.clone();
            std::thread::spawn(move || {
                let start = std::time::Instant::now();
                (q.pop_wait(Duration::from_secs(5)), start.elapsed())
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        q.wake();
        let (item, took) = waiter.join().unwrap();
        assert_eq!(item, None);
        assert!(took < Duration::from_secs(1));
    }
}
