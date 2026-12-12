//! Size ownership and one connection's bounded PTY output queue.

use std::collections::VecDeque;
use std::time::Duration;

use super::protocol::TerminalSize;

pub const OUTPUT_INTERVAL: Duration = Duration::from_nanos(33_333_334);
const CHUNK: usize = 32 * 1024;
const BACKLOG: usize = 512 * 1024;

const DESKTOP_INITIAL: TerminalSize = TerminalSize { cols: 80, rows: 24 };

pub struct SizeOwner {
    desktop: Option<TerminalSize>,
    phone: Option<TerminalSize>,
}

impl SizeOwner {
    pub fn new(phone: Option<TerminalSize>) -> Self {
        Self {
            desktop: None,
            phone,
        }
    }

    pub fn current(&self) -> TerminalSize {
        self.phone.or(self.desktop).unwrap_or(DESKTOP_INITIAL)
    }

    pub fn layout(&mut self, size: TerminalSize, changed: bool) {
        // The first layout establishes the baseline, not a desktop resize.
        if self.desktop.replace(size).is_some() && changed {
            self.desktop_input();
        }
    }

    pub fn desktop_input(&mut self) {
        self.phone = None;
    }

    pub fn phone(&mut self, size: TerminalSize) {
        self.phone = Some(size);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Output { offset: u64, bytes: Vec<u8> },
    Size(TerminalSize),
    Resync,
    Exit(Option<i32>),
}

enum State {
    Live,
    Overrun,
    Paused,
}

/// Output and size changes in the order the desktop produced them: a size
/// applies to the bytes after it, never to bytes already queued.
enum Item {
    Bytes(VecDeque<u8>),
    Size(TerminalSize),
}

pub struct Feed {
    offset: u64,
    state: State,
    queue: VecDeque<Item>,
    pending: usize,
    exit: Option<Option<i32>>,
}

impl Feed {
    pub fn new(offset: u64) -> Self {
        Self {
            offset,
            state: State::Live,
            queue: VecDeque::new(),
            pending: 0,
            exit: None,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.exit.is_some() || !matches!(self.state, State::Live) || bytes.is_empty() {
            return;
        }
        if self.pending + bytes.len() > BACKLOG {
            self.state = State::Overrun;
            self.queue.clear();
            self.pending = 0;
            return;
        }
        self.pending += bytes.len();
        if let Some(Item::Bytes(last)) = self.queue.back_mut() {
            last.extend(bytes);
        } else {
            self.queue
                .push_back(Item::Bytes(bytes.iter().copied().collect()));
        }
    }

    pub fn size(&mut self, size: TerminalSize) {
        if !matches!(self.state, State::Live) {
            return;
        }
        // Consecutive sizes with no output between them: only the latest matters.
        if let Some(Item::Size(last)) = self.queue.back_mut() {
            *last = size;
        } else {
            self.queue.push_back(Item::Size(size));
        }
    }

    pub fn exit(&mut self, code: Option<i32>) {
        self.exit = Some(code);
    }

    /// The phone's copy can't follow from here (the alternate screen it
    /// attached in closed): drop what is queued and ask it to attach again.
    pub fn resync(&mut self) {
        if matches!(self.state, State::Live) {
            self.state = State::Overrun;
            self.queue.clear();
            self.pending = 0;
        }
    }

    pub fn next(&mut self, since_output: Option<Duration>) -> Option<Delivery> {
        match self.state {
            State::Overrun => {
                self.state = State::Paused;
                return Some(Delivery::Resync);
            }
            State::Paused => return self.exit.take().map(Delivery::Exit),
            State::Live => {}
        }
        match self.queue.front_mut() {
            Some(Item::Size(size)) => {
                let size = *size;
                self.queue.pop_front();
                Some(Delivery::Size(size))
            }
            Some(Item::Bytes(pending)) => {
                if since_output.is_some_and(|elapsed| elapsed < OUTPUT_INTERVAL) {
                    return None;
                }
                let bytes: Vec<_> = pending.drain(..pending.len().min(CHUNK)).collect();
                if pending.is_empty() {
                    self.queue.pop_front();
                }
                self.pending -= bytes.len();
                let offset = self.offset;
                self.offset += bytes.len() as u64;
                Some(Delivery::Output { offset, bytes })
            }
            None => self.exit.take().map(Delivery::Exit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_layout_and_repaints_keep_phone_size_until_desktop_use() {
        let phone = TerminalSize { cols: 40, rows: 20 };
        let desktop = TerminalSize {
            cols: 100,
            rows: 80,
        };
        let resized = TerminalSize {
            cols: 101,
            rows: 80,
        };
        let mut owner = SizeOwner::new(Some(phone));
        owner.layout(desktop, true);
        owner.layout(desktop, false);
        assert_eq!(owner.current(), phone);
        owner.desktop_input();
        assert_eq!(owner.current(), desktop);
        owner.phone(phone);
        assert_eq!(owner.current(), phone);
        owner.layout(resized, true);
        assert_eq!(owner.current(), resized);
        owner.phone(phone);
        assert_eq!(owner.current(), phone);
    }

    #[test]
    fn combines_bytes_without_gaps_and_drains_at_rate_before_exit() {
        let mut feed = Feed::new(23);
        let size = TerminalSize { cols: 30, rows: 20 };
        feed.size(size);
        feed.push(b"a");
        feed.push(&vec![0xff; CHUNK]);
        feed.exit(Some(23));
        assert_eq!(feed.next(None), Some(Delivery::Size(size)));
        let mut combined = vec![0xff; CHUNK];
        combined[0] = b'a';
        assert_eq!(
            feed.next(None),
            Some(Delivery::Output {
                offset: 23,
                bytes: combined
            })
        );
        assert_eq!(
            feed.next(Some(OUTPUT_INTERVAL - Duration::from_nanos(1))),
            None
        );
        assert_eq!(
            feed.next(Some(OUTPUT_INTERVAL)),
            Some(Delivery::Output {
                offset: 23 + CHUNK as u64,
                bytes: vec![0xff]
            })
        );
        assert_eq!(
            feed.next(Some(Duration::ZERO)),
            Some(Delivery::Exit(Some(23)))
        );
        assert_eq!(feed.next(None), None);
    }

    #[test]
    fn resize_follows_output_already_queued() {
        let mut feed = Feed::new(7);
        let size = TerminalSize { cols: 30, rows: 20 };
        let next_size = TerminalSize { cols: 40, rows: 20 };
        feed.push(b"old");
        feed.size(size);
        feed.push(b"new");
        feed.size(next_size);
        assert_eq!(feed.next(Some(Duration::ZERO)), None);
        assert_eq!(
            feed.next(None),
            Some(Delivery::Output {
                offset: 7,
                bytes: b"old".to_vec()
            })
        );
        assert_eq!(feed.next(Some(Duration::ZERO)), Some(Delivery::Size(size)));
        assert_eq!(feed.next(Some(Duration::ZERO)), None);
        assert_eq!(
            feed.next(Some(OUTPUT_INTERVAL)),
            Some(Delivery::Output {
                offset: 10,
                bytes: b"new".to_vec()
            })
        );
        assert_eq!(
            feed.next(Some(Duration::ZERO)),
            Some(Delivery::Size(next_size))
        );
        assert_eq!(feed.next(None), None);
    }

    #[test]
    fn resync_drops_pending_output_once() {
        let mut feed = Feed::new(0);
        feed.push(b"lost");
        feed.resync();
        feed.resync();
        feed.push(b"after");
        assert_eq!(feed.next(None), Some(Delivery::Resync));
        assert_eq!(feed.next(None), None);
    }

    #[test]
    fn overrun_resyncs_once_at_more_than_512_kib_and_clears_pending() {
        let bytes = vec![0; BACKLOG];
        let mut slow = Feed::new(0);
        let mut fast = Feed::new(0);
        slow.push(&bytes);
        fast.push(&bytes);
        assert!(matches!(
            fast.next(None),
            Some(Delivery::Output { offset: 0, .. })
        ));
        slow.push(b"x");
        fast.push(b"x");
        assert_eq!(slow.next(Some(Duration::ZERO)), Some(Delivery::Resync));
        slow.push(b"y");
        assert_eq!(slow.next(None), None);
        assert!(
            matches!(fast.next(None), Some(Delivery::Output { offset, .. }) if offset == CHUNK as u64)
        );
        slow.exit(None);
        assert_eq!(slow.next(None), Some(Delivery::Exit(None)));
    }
}
