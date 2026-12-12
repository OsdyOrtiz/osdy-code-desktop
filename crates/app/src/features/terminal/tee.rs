//! Pass-through PTY with a bounded queue per attached connection.

use std::io::{self, Read};
use std::sync::{Arc, Weak};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use gentle_core::remote::protocol::TerminalSize;
use gentle_core::remote::terminals::Feed;
use polling::{Event, PollMode, Poller};

pub(crate) type TerminalFeed = Arc<FairMutex<Feed>>;

#[derive(Default)]
pub(super) struct Output {
    offset: u64,
    listeners: Vec<Weak<FairMutex<Feed>>>,
}

impl Output {
    /// Called under the same grid lease used by `EventLoop::pty_read` so
    /// no read can be counted before its bytes reach the grid.
    pub(super) fn attach(&mut self) -> (u64, TerminalFeed) {
        self.listeners
            .retain(|listener| listener.strong_count() != 0);
        let feed = Arc::new(FairMutex::new(Feed::new(self.offset)));
        self.listeners.push(Arc::downgrade(&feed));
        (self.offset, feed)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.offset += bytes.len() as u64;
        self.publish(|feed| feed.push(bytes));
    }

    pub(super) fn size(&mut self, size: TerminalSize) {
        self.publish(|feed| feed.size(size));
    }

    pub(super) fn exit(&mut self, code: Option<i32>) {
        self.publish(|feed| feed.exit(code));
        self.listeners.clear();
    }

    fn publish(&mut self, update: impl Fn(&mut Feed)) {
        self.listeners.retain(|listener| {
            let Some(feed) = listener.upgrade() else {
                return false;
            };
            update(&mut feed.lock());
            true
        });
    }
}

pub(super) struct TeePty(pub tty::Pty, pub Arc<FairMutex<Output>>);

impl Read for TeePty {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.reader().read(buf)?;
        if n != 0 {
            self.1.lock().bytes(&buf[..n]);
        }
        Ok(n)
    }
}

impl EventedReadWrite for TeePty {
    type Reader = Self;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    unsafe fn register(
        &mut self,
        poll: &Arc<Poller>,
        event: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        // SAFETY: the wrapper owns the PTY until EventLoop deregisters it.
        unsafe { self.0.register(poll, event, mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.0.reregister(poll, event, mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.0.deregister(poll)
    }

    fn reader(&mut self) -> &mut Self::Reader {
        self
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.0.writer()
    }
}

impl EventedPty for TeePty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.0.next_child_event()
    }
}

impl OnResize for TeePty {
    fn on_resize(&mut self, size: WindowSize) {
        self.0.on_resize(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::remote::terminals::Delivery;

    #[test]
    fn a_new_attachment_starts_at_the_current_byte_offset() {
        let mut out = Output::default();
        out.bytes(b"old");
        let (offset, phone) = out.attach();
        assert_eq!(offset, 3);
        out.bytes(b"abc");
        let (offset, second) = out.attach();
        assert_eq!(offset, 6);
        out.bytes(b"de");
        assert_eq!(
            phone.lock().next(None),
            Some(Delivery::Output {
                offset: 3,
                bytes: b"abcde".to_vec()
            })
        );
        assert_eq!(
            second.lock().next(None),
            Some(Delivery::Output {
                offset: 6,
                bytes: b"de".to_vec()
            })
        );
        drop(phone);
        out.exit(None);
        assert_eq!(second.lock().next(None), Some(Delivery::Exit(None)));
    }
}
