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
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let Some(origin) = Origin::parse(url) else {
            return;
        };
        self.order
            .insert(origin, NEXT.fetch_add(1, Ordering::Relaxed));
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

/// Tokenize printable PTY output across reads without storing whole lines or
/// control strings. Use the agent's detector on each completed token.
#[derive(Default)]
pub(super) struct PreviewScan {
    pub(super) urls: PreviewUrls,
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
            if !self.oversized
                && let Ok(text) = std::str::from_utf8(&self.token)
            {
                for word in text.split_whitespace() {
                    if let Some(url) = web::loopback_url(word) {
                        self.urls.remember(&url);
                    }
                }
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
