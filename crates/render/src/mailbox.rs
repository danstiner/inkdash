//! One slot between threads: the latest post replaces one nobody has read.

use std::sync::{Mutex, MutexGuard};

/// Made once with its value; posting and taking move nothing but the contents.
pub struct Mailbox<T> {
    inner: Mutex<(T, bool)>,
}

impl<T> Mailbox<T> {
    pub fn new(value: T) -> Self {
        Mailbox {
            inner: Mutex::new((value, false)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, (T, bool)> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fills the slot, which holds a value left by an earlier take or post: `fill` must
    /// overwrite all of it. An unread post is lost, and the call says whether there was one.
    pub fn post(&self, fill: impl FnOnce(&mut T)) -> bool {
        let mut slot = self.lock();
        fill(&mut slot.0);
        std::mem::replace(&mut slot.1, true)
    }

    /// Swaps the post, if there is an unread one, with `into`, and says whether it did. The
    /// slot then holds what `into` held, for the next post to overwrite.
    pub fn take(&self, into: &mut T) -> bool {
        let mut slot = self.lock();
        let unread = std::mem::take(&mut slot.1);
        if unread {
            std::mem::swap(&mut slot.0, into);
        }
        unread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_post_replaces_an_unread_one() {
        let mail = Mailbox::new(Vec::<u8>::new());
        let set = |v: &mut Vec<u8>, bytes: &[u8]| {
            v.clear();
            v.extend_from_slice(bytes);
        };
        assert!(!mail.post(|v| set(v, b"first")));
        assert!(
            mail.post(|v| set(v, b"second")),
            "the replaced post is reported"
        );
        let mut mine = Vec::new();
        assert!(mail.take(&mut mine));
        assert_eq!(mine, b"second");
        assert!(!mail.take(&mut mine), "a post is read once");
        assert_eq!(mine, b"second");
    }

    #[test]
    fn a_post_after_a_take_is_a_new_post() {
        let mail = Mailbox::new(0);
        let mut mine = 0;
        mail.post(|v| *v = 1);
        assert!(mail.take(&mut mine));
        mail.post(|v| *v = 2);
        assert!(mail.take(&mut mine));
        assert_eq!(mine, 2);
    }

    #[test]
    fn taking_keeps_both_buffers_so_nothing_is_allocated() {
        let mail = Mailbox::new(Vec::<u8>::with_capacity(64));
        let mut mine = Vec::<u8>::with_capacity(64);
        mail.post(|v| {
            v.clear();
            v.extend_from_slice(&[7; 40]);
        });
        assert!(mail.take(&mut mine));
        assert_eq!((mine.len(), mine.capacity()), (40, 64));
    }
}
