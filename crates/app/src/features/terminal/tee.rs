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

/// Bytes kept from the last point the stream was at rest; past this, a new
/// attachment starts mid-sequence rather than holding more.
const TAIL_LIMIT: usize = 256 * 1024;

#[derive(Default)]
pub(super) struct Output {
    offset: u64,
    /// Where the stream last stood at rest: nothing half-parsed, no
    /// synchronized update open. The grid reflects every byte before it and
    /// none after it, so a snapshot plus `tail` replays exactly.
    rest: u64,
    tail: Vec<u8>,
    scan: Scan,
    listeners: Vec<Listener>,
}

struct Listener {
    feed: Weak<FairMutex<Feed>>,
    /// Attached while the alternate screen was open: its snapshot had no
    /// primary screen to return to.
    alternate: bool,
}

impl Output {
    /// Called under the same grid lease used by `EventLoop::pty_read` so
    /// no read can be counted before its bytes reach the parser.
    pub(super) fn attach(&mut self, alternate: bool) -> (u64, TerminalFeed) {
        self.listeners
            .retain(|listener| listener.feed.strong_count() != 0);
        let mut feed = Feed::new(self.rest);
        feed.push(&self.tail);
        let feed = Arc::new(FairMutex::new(feed));
        self.listeners.push(Listener {
            feed: Arc::downgrade(&feed),
            alternate,
        });
        (self.rest, feed)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.offset += bytes.len() as u64;
        match self.scan_to_rest(bytes) {
            Some(end) => {
                self.rest = self.offset - (bytes.len() - end) as u64;
                self.tail.clear();
                self.tail.extend_from_slice(&bytes[end..]);
            }
            None => self.tail.extend_from_slice(bytes),
        }
        if self.tail.len() > TAIL_LIMIT {
            self.rest = self.offset;
            self.tail.clear();
        }
        self.publish(|feed| feed.push(bytes));
        if std::mem::take(&mut self.scan.left_alternate) {
            for listener in &mut self.listeners {
                if std::mem::take(&mut listener.alternate)
                    && let Some(feed) = listener.feed.upgrade()
                {
                    feed.lock().resync();
                }
            }
        }
    }

    /// Advances the scanner over `bytes` and returns the index just past the
    /// last byte after which the stream was at rest.
    fn scan_to_rest(&mut self, bytes: &[u8]) -> Option<usize> {
        let mut last = None;
        for (index, &byte) in bytes.iter().enumerate() {
            self.scan.advance(byte);
            if self.scan.at_rest() {
                last = Some(index + 1);
            }
        }
        last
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
            let Some(feed) = listener.feed.upgrade() else {
                return false;
            };
            update(&mut feed.lock());
            true
        });
    }
}

/// Just enough of the VT parser's states to know where a sequence or a
/// synchronized update (`CSI ? 2026 h` … `l`) begins and ends.
#[derive(Default)]
struct Scan {
    state: State,
    params: Vec<u8>,
    synchronized: bool,
    alternate: bool,
    /// The alternate screen closed since the last check.
    left_alternate: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Utf8(u8),
    Escape,
    EscapeIntermediate,
    Csi,
    /// OSC, DCS, SOS, PM and APC: a string ended by BEL (OSC) or ST.
    Text {
        bell: bool,
    },
    TextEscape,
}

impl Scan {
    fn at_rest(&self) -> bool {
        self.state == State::Ground && !self.synchronized
    }

    fn advance(&mut self, byte: u8) {
        // CAN and SUB abort any sequence; ESC starts a new one.
        if matches!(byte, 0x18 | 0x1a) && !matches!(self.state, State::Ground | State::Utf8(_)) {
            self.state = State::Ground;
            return;
        }
        match self.state {
            State::Ground => self.ground(byte),
            State::Utf8(left) => {
                if (0x80..=0xbf).contains(&byte) {
                    self.state = if left > 1 {
                        State::Utf8(left - 1)
                    } else {
                        State::Ground
                    };
                } else {
                    self.state = State::Ground;
                    self.ground(byte);
                }
            }
            State::Escape => match byte {
                0x1b => {}
                b'[' => {
                    self.params.clear();
                    self.state = State::Csi;
                }
                b']' => self.state = State::Text { bell: true },
                b'P' | b'X' | b'^' | b'_' => self.state = State::Text { bell: false },
                0x20..=0x2f => self.state = State::EscapeIntermediate,
                0x30..=0x7e => self.state = State::Ground,
                _ => {}
            },
            State::EscapeIntermediate => match byte {
                0x1b => self.state = State::Escape,
                0x30..=0x7e => self.state = State::Ground,
                _ => {}
            },
            State::Csi => match byte {
                0x1b => self.state = State::Escape,
                0x40..=0x7e => {
                    let set = match byte {
                        b'h' => Some(true),
                        b'l' => Some(false),
                        _ => None,
                    };
                    if let Some(set) = set {
                        match self.params.as_slice() {
                            b"?2026" => self.synchronized = set,
                            b"?1049" | b"?1047" | b"?47" => {
                                self.left_alternate |= self.alternate && !set;
                                self.alternate = set;
                            }
                            _ => {}
                        }
                    }
                    self.state = State::Ground;
                }
                _ => {
                    if self.params.len() < 16 {
                        self.params.push(byte);
                    }
                }
            },
            State::Text { bell } => match byte {
                0x07 if bell => self.state = State::Ground,
                0x1b => self.state = State::TextEscape,
                _ => {}
            },
            State::TextEscape => {
                if byte == b'\\' {
                    self.state = State::Ground;
                } else {
                    self.state = State::Escape;
                    self.advance(byte);
                }
            }
        }
    }

    fn ground(&mut self, byte: u8) {
        self.state = match byte {
            0x1b => State::Escape,
            0xc2..=0xdf => State::Utf8(1),
            0xe0..=0xef => State::Utf8(2),
            0xf0..=0xf4 => State::Utf8(3),
            _ => State::Ground,
        };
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
    use super::super::{TermDims, snapshot};
    use super::*;
    use alacritty_terminal::Term;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;
    use gentle_core::remote::terminals::Delivery;

    fn assert_attach_continues_parsing(prefix: &[u8], suffix: &[u8]) {
        let dims = TermDims {
            columns: 12,
            lines: 2,
        };
        let mut desktop = Term::new(Config::default(), &dims, VoidListener);
        let mut phone = Term::new(Config::default(), &dims, VoidListener);
        let mut parser: Processor = Processor::new();
        let mut replay: Processor = Processor::new();
        let mut out = Output::default();

        out.bytes(prefix);
        parser.advance(&mut desktop, prefix);
        let (offset, feed) = out.attach(false);
        replay.advance(&mut phone, snapshot::fit(&desktop, "r", offset).as_bytes());

        out.bytes(suffix);
        parser.advance(&mut desktop, suffix);
        let Some(Delivery::Output {
            offset: first,
            bytes,
        }) = feed.lock().next(None)
        else {
            panic!("attachment received no terminal output");
        };
        assert_eq!(first, offset);
        assert_eq!(
            offset + bytes.len() as u64,
            (prefix.len() + suffix.len()) as u64
        );
        replay.advance(&mut phone, &bytes);
        for col in 0..dims.columns {
            assert_eq!(
                phone.grid()[Line(0)][Column(col)],
                desktop.grid()[Line(0)][Column(col)]
            );
        }
    }

    #[test]
    fn closing_the_alternate_screen_resyncs_only_phones_attached_in_it() {
        let mut out = Output::default();
        out.bytes(b"primary\x1b[?1049h");
        let (_, inside) = out.attach(true);
        out.bytes(b"vim");
        let (_, later) = out.attach(true);
        let (_, primary) = out.attach(false);
        out.bytes(b"\x1b[?1049l$ ");
        assert_eq!(inside.lock().next(None), Some(Delivery::Resync));
        assert_eq!(later.lock().next(None), Some(Delivery::Resync));
        assert!(matches!(
            primary.lock().next(None),
            Some(Delivery::Output { .. })
        ));
        // A second exit with nobody attached inside changes nothing.
        out.bytes(b"\x1b[?1049h\x1b[?1049l");
        assert!(matches!(
            primary.lock().next(None),
            Some(Delivery::Output { .. })
        ));
    }

    #[test]
    fn attach_during_a_split_utf8_character() {
        assert_attach_continues_parsing(b"ok \xe7\x95", b"\x8c!");
    }

    #[test]
    fn attach_during_a_split_escape_sequence() {
        assert_attach_continues_parsing(b"ok \x1b[3", b"1mX");
    }

    #[test]
    fn attach_during_a_synchronized_update() {
        assert_attach_continues_parsing(b"ok \x1b[?2026hupdate", b"!\x1b[?2026l");
    }

    #[test]
    fn a_new_attachment_starts_at_the_current_byte_offset() {
        let mut out = Output::default();
        out.bytes(b"old");
        let (offset, phone) = out.attach(false);
        assert_eq!(offset, 3);
        out.bytes(b"abc");
        let (offset, second) = out.attach(false);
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
