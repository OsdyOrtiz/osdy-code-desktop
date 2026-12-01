//! Metadata limits for a portable manual draft.

use super::document::{MAX_CAPTURES, MAX_DOCUMENT, MAX_PNG, MAX_STEPS, capture_name};

pub const MANIFEST: &str = "draft.json";
pub const MAX_ENTRIES: usize = 1 + MAX_STEPS;

pub struct Budget(u64);

impl Budget {
    pub fn new(entries: usize) -> Option<Self> {
        (1..=MAX_ENTRIES)
            .contains(&entries)
            .then_some(Self(MAX_CAPTURES as u64))
    }

    /// Check the flat, canonical name and declared size before opening a payload.
    pub fn accept(&mut self, name: &str, size: u64) -> Option<()> {
        let limit = if name == MANIFEST {
            MAX_DOCUMENT
        } else if capture_name(name) {
            MAX_PNG
        } else {
            return None;
        };
        if size > limit as u64 {
            return None;
        }
        self.0 = self.0.checked_sub(size)?;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_canonical_flat_names() {
        let png = format!("capture-{}.png", "ab01".repeat(16));
        let mut budget = Budget::new(2).unwrap();
        assert!(budget.accept(MANIFEST, 1).is_some());
        assert!(budget.accept(&png, 1).is_some());
        for name in [
            "draft.json/",
            "draft.json\\",
            "./draft.json",
            "../draft.json",
            "/draft.json",
            "dir/draft.json",
            "dir\\draft.json",
            "C:draft.json",
            "notes.txt",
            "draft.json\0",
            "capture-aa.png",
            &png.to_uppercase(),
        ] {
            assert!(budget.accept(name, 1).is_none(), "{name:?}");
        }
    }

    #[test]
    fn bounds_entry_count_individual_sizes_and_total() {
        assert!(Budget::new(0).is_none());
        assert!(Budget::new(MAX_ENTRIES + 1).is_none());
        let mut budget = Budget::new(MAX_ENTRIES).unwrap();
        let png = format!("capture-{}.png", "a".repeat(64));
        let manifest_size = MAX_DOCUMENT as u64;
        let png_size = MAX_PNG as u64;
        assert!(budget.accept(MANIFEST, manifest_size + 1).is_none());
        assert!(budget.accept(&png, png_size + 1).is_none());
        assert!(budget.accept(MANIFEST, manifest_size).is_some());
        let remaining = MAX_CAPTURES as u64 - manifest_size;
        for _ in 0..remaining / png_size {
            assert!(budget.accept(&png, png_size).is_some());
        }
        assert!(budget.accept(&png, remaining % png_size + 1).is_none());
        assert!(budget.accept(&png, remaining % png_size).is_some());
        assert!(budget.accept(&png, 1).is_none());
    }
}
