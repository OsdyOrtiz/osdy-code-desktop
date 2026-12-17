//! Messages held by the desktop until the current agent run settles.

use std::collections::VecDeque;

pub struct HeldMessage<A> {
    pub id: usize,
    pub text: String,
    pub attachments: A,
}

pub struct HeldQueue<A> {
    messages: VecDeque<HeldMessage<A>>,
    next_id: usize,
    paused: bool,
}

impl<A> Default for HeldQueue<A> {
    fn default() -> Self {
        Self {
            messages: VecDeque::new(),
            next_id: 0,
            paused: false,
        }
    }
}

impl<A> HeldQueue<A> {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &HeldMessage<A>> {
        self.messages.iter()
    }

    pub fn push(&mut self, text: String, attachments: A) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.messages.push_back(HeldMessage {
            id,
            text,
            attachments,
        });
        id
    }

    pub fn edit(&mut self, id: usize, text: String) -> bool {
        let Some(message) = self.messages.iter_mut().find(|message| message.id == id) else {
            return false;
        };
        message.text = text;
        true
    }

    pub fn remove(&mut self, id: usize) -> Option<HeldMessage<A>> {
        let index = self.messages.iter().position(|message| message.id == id)?;
        let removed = self.messages.remove(index);
        if self.is_empty() {
            self.paused = false;
        }
        removed
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Take only on a real running-to-idle transition, never a repeated idle record.
    pub fn turn_ended(&mut self, was_running: bool) -> Option<HeldMessage<A>> {
        if self.is_empty() {
            self.paused = false;
        }
        if !was_running || self.paused {
            return None;
        }
        self.messages.pop_front()
    }

    /// Explicitly restart a paused queue, dispatching just its head.
    pub fn resume(&mut self) -> Option<HeldMessage<A>> {
        if std::mem::take(&mut self.paused) {
            self.messages.pop_front()
        } else {
            None
        }
    }

    /// A refused dispatch keeps its place and can only be retried explicitly.
    pub fn restore_front(&mut self, entry: HeldMessage<A>) {
        self.messages.push_front(entry);
        self.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::HeldQueue;

    #[test]
    fn editing_and_removing_keep_order_and_attachments() {
        let mut queue = HeldQueue::default();
        let first = queue.push("first".into(), None);
        let middle = queue.push("middle".into(), Some("image"));
        let remove = queue.push("remove".into(), None);
        let last = queue.push("last".into(), Some("file"));

        assert!(queue.edit(middle, "edited".into()));
        assert_eq!(queue.remove(remove).unwrap().text, "remove");
        assert!(!queue.edit(remove, "not queued".into()));
        assert!(queue.remove(remove).is_none());
        assert_eq!(
            queue
                .iter()
                .map(|entry| (entry.id, entry.text.as_str(), entry.attachments))
                .collect::<Vec<_>>(),
            [
                (first, "first", None),
                (middle, "edited", Some("image")),
                (last, "last", Some("file"))
            ]
        );
    }

    #[test]
    fn each_turn_end_takes_at_most_one_message() {
        let mut queue = HeldQueue::default();
        queue.push("first".into(), ());
        let second = queue.push("second".into(), ());

        assert!(queue.turn_ended(false).is_none(), "no running turn ended");
        assert_eq!(queue.turn_ended(true).unwrap().text, "first");
        assert!(
            queue.turn_ended(false).is_none(),
            "a repeated idle event is not a turn"
        );
        assert!(queue.edit(second, "updated".into()));
        assert_eq!(queue.turn_ended(true).unwrap().text, "updated");
        assert!(queue.turn_ended(true).is_none());
        assert!(queue.is_empty());
    }

    #[test]
    fn stopping_retains_everything_until_explicit_resume() {
        let mut queue = HeldQueue::default();
        let first = queue.push("first".into(), Some("image"));
        queue.pause();
        assert!(queue.is_paused());
        assert!(queue.turn_ended(true).is_none());
        assert!(queue.edit(first, "updated while paused".into()));
        queue.push("second".into(), None);
        assert!(queue.turn_ended(true).is_none());
        let next = queue.resume().unwrap();
        assert_eq!(
            (next.text.as_str(), next.attachments),
            ("updated while paused", Some("image"))
        );
        assert!(queue.resume().is_none(), "resume cannot dispatch twice");
        assert_eq!(queue.turn_ended(true).unwrap().text, "second");
    }
}
