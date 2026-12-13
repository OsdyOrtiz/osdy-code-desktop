//! Preview URLs printed by terminal panes or agents, ordered at capture time.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use gentle_core::remote::previews::{self, Origin};
use gentle_core::web;

/// A single source's newest loopback URLs. Both sources share one sequence so
/// the newest URL wins even if the same origin was printed in the same tick.
#[derive(Default)]
pub(crate) struct PreviewUrls {
    urls: Vec<String>,
    order: HashMap<Origin, u64>,
}

impl PreviewUrls {
    pub(crate) fn remember(&mut self, url: &str) {
        self.remember_at(url, next_order());
    }

    fn remember_at(&mut self, url: &str, order: u64) {
        let Some(origin) = Origin::parse(url) else {
            return;
        };
        self.order.insert(origin, order);
        previews::remember(&mut self.urls, url);
        if self.order.len() > self.urls.len() {
            self.order.retain(|origin, _| {
                self.urls
                    .iter()
                    .any(|url| Origin::parse(url).as_ref() == Some(origin))
            });
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, &str)> {
        self.urls
            .iter()
            .filter_map(|url| Some((*self.order.get(&Origin::parse(url)?)?, url.as_str())))
    }
}

fn next_order() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Tokenize printable PTY output across reads without storing whole lines or
/// control strings. Keep the trailing token provisional until delimited.
#[derive(Default)]
pub(super) struct PreviewScan {
    urls: PreviewUrls,
    pending: PreviewUrls,
    token: Vec<u8>,
    oversized: bool,
    escape: Escape,
}

#[derive(Clone, Copy, Default)]
enum Escape {
    #[default]
    Text,
    Start,
    Intermediate,
    Csi,
    ControlString {
        osc: bool,
    },
}

const MAX_TOKEN: usize = 4096;

impl PreviewScan {
    pub(super) fn push(&mut self, bytes: &[u8]) {
        use Escape::*;
        for &byte in bytes {
            self.escape = match (self.escape, byte) {
                (_, 0x1b) => Start,
                (Start, b'[') => Csi,
                (Start, b']' | b'P' | b'X' | b'^' | b'_') => ControlString { osc: byte == b']' },
                (Start | Intermediate, 0x20..=0x2f) => Intermediate,
                (Csi, 0x20..=0x3f) => Csi,
                (ControlString { osc: true }, 0x07) | (ControlString { .. }, 0x18 | 0x1a) => Text,
                (state @ ControlString { .. }, _) => state,
                (Text, _) => {
                    self.push_text(byte);
                    Text
                }
                _ => Text,
            };
        }
        self.scan_token();
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &str)> {
        self.urls.iter().chain(self.pending.iter())
    }

    fn scan_token(&mut self) {
        let previous = std::mem::take(&mut self.pending);
        if !self.oversized
            && let Ok(text) = std::str::from_utf8(&self.token)
        {
            for word in text.split_whitespace() {
                if let Some(url) = web::loopback_url(word) {
                    // An unchanged token (including a delimiter arriving in the
                    // next read) must not become newer than another source.
                    let order = previous
                        .iter()
                        .find_map(|(order, seen)| (seen == url).then_some(order))
                        .unwrap_or_else(next_order);
                    self.pending.remember_at(&url, order);
                }
            }
        }
    }

    fn push_text(&mut self, byte: u8) {
        // The detector accepts URLs in prose. Splitting at its delimiters
        // allows multiple URLs per line without storing the whole line.
        if byte.is_ascii_control()
            || matches!(
                byte,
                b' ' | b'"' | b'\'' | b'`' | b'<' | b'>' | b'(' | b')' | b'{' | b'}' | b',' | b';'
            )
        {
            self.scan_token();
            for (order, url) in std::mem::take(&mut self.pending).iter() {
                self.urls.remember_at(url, order);
            }
            self.token.clear();
            self.oversized = false;
        } else if self.token.len() < MAX_TOKEN {
            self.token.push(byte);
        } else {
            self.oversized = true;
        }
    }
}
