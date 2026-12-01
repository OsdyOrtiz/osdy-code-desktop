//! Metadata limits for a portable manual draft.

use std::io::{self, Read, Seek, SeekFrom};

use super::document::{MAX_CAPTURES, MAX_DOCUMENT, MAX_PNG, MAX_STEPS, capture_name};

pub const MANIFEST: &str = "draft.json";
pub const MAX_ENTRIES: usize = 1 + MAX_STEPS;

// A package only needs short flat names and kilobytes of headers in total.
// Allow extra metadata and compression overhead without indexing arbitrary ZIPs.
const MAX_DIRECTORY: u64 = MAX_ENTRIES as u64 * 4096;
const MAX_COMMENT: usize = u16::MAX as usize;
const MAX_ARCHIVE: u64 = MAX_CAPTURES as u64 + 2 * MAX_DIRECTORY + MAX_COMMENT as u64 + 128;
const EOCD_LEN: usize = 22;
const ZIP64_LOCATOR_LEN: usize = 20;

/// Check ZIP limits before indexing and retain the original on-disk names.
/// The ZIP decoder can replace even `name_raw()` with Unicode Path metadata.
pub fn zip_directory(reader: &mut (impl Read + Seek)) -> io::Result<Vec<(u64, Vec<u8>)>> {
    let len = reader.seek(SeekFrom::End(0))?;
    if len > MAX_ARCHIVE {
        return Err(zip_limit());
    }
    let tail_len = len.min((EOCD_LEN + MAX_COMMENT + ZIP64_LOCATOR_LEN) as u64) as usize;
    let tail_start = len - tail_len as u64;
    let mut tail = vec![0; tail_len];
    reader.seek(SeekFrom::Start(tail_start))?;
    reader.read_exact(&mut tail)?;
    let end = tail
        .windows(EOCD_LEN)
        .rposition(|block| block.starts_with(b"PK\x05\x06"))
        .ok_or_else(invalid_zip)?;
    let footer = &tail[end..];
    if footer.len() != EOCD_LEN + usize::from(le16(footer, 20)) || le32(footer, 4) != 0 {
        return Err(invalid_zip());
    }
    let end_offset = tail_start + end as u64;
    let disk_count = le16(footer, 8);
    let count = le16(footer, 10);
    let size = le32(footer, 12);
    let offset = le32(footer, 16);
    let locator = end
        .checked_sub(ZIP64_LOCATOR_LEN)
        .filter(|&pos| tail[pos..end].starts_with(b"PK\x06\x07"));
    let (count, size, offset, directory_end) = if let Some(locator) = locator {
        let record = &tail[locator..end];
        if le32(record, 4) != 0 || le32(record, 16) != 1 {
            return Err(invalid_zip());
        }
        let zip64_offset = le64(record, 8);
        let locator_offset = tail_start + locator as u64;
        if zip64_offset > locator_offset || locator_offset - zip64_offset < 56 {
            return Err(invalid_zip());
        }
        let mut zip64 = [0; 56];
        reader.seek(SeekFrom::Start(zip64_offset))?;
        reader.read_exact(&mut zip64)?;
        if !zip64.starts_with(b"PK\x06\x06")
            || le64(&zip64, 4) != locator_offset - zip64_offset - 12
            || le64(&zip64, 16) != 0
        {
            return Err(invalid_zip());
        }
        let count64 = le64(&zip64, 32);
        let size64 = le64(&zip64, 40);
        let offset64 = le64(&zip64, 48);
        check_zip_limits(le64(&zip64, 24), count64, size64)?;
        if (disk_count != u16::MAX && u64::from(disk_count) != count64)
            || (count != u16::MAX && u64::from(count) != count64)
            || (size != u32::MAX && u64::from(size) != size64)
            || (offset != u32::MAX && u64::from(offset) != offset64)
        {
            return Err(invalid_zip());
        }
        (count64, size64, offset64, zip64_offset)
    } else {
        let count = u64::from(count);
        let size = u64::from(size);
        check_zip_limits(u64::from(disk_count), count, size)?;
        (count, size, u64::from(offset), end_offset)
    };
    if offset.checked_add(size) != Some(directory_end) {
        return Err(invalid_zip());
    }

    let mut pos = offset;
    let mut names = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let mut entry = [0; 46];
        if directory_end - pos < entry.len() as u64 {
            return Err(invalid_zip());
        }
        reader.seek(SeekFrom::Start(pos))?;
        reader.read_exact(&mut entry)?;
        if !entry.starts_with(b"PK\x01\x02") {
            return Err(invalid_zip());
        }
        let name_len = le16(&entry, 28);
        let next = pos
            + entry.len() as u64
            + u64::from(name_len)
            + u64::from(le16(&entry, 30))
            + u64::from(le16(&entry, 32));
        if next > directory_end {
            return Err(invalid_zip());
        }
        let mut raw = vec![0; usize::from(name_len)];
        reader.read_exact(&mut raw)?;
        names.push((pos, raw));
        pos = next;
    }
    if pos != directory_end {
        return Err(invalid_zip());
    }
    Ok(names)
}

fn check_zip_limits(disk_count: u64, count: u64, size: u64) -> io::Result<()> {
    if disk_count > MAX_ENTRIES as u64 || count > MAX_ENTRIES as u64 || size > MAX_DIRECTORY {
        return Err(zip_limit());
    }
    if count == 0 || disk_count != count {
        return Err(invalid_zip());
    }
    Ok(())
}

fn zip_limit() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Manual draft ZIP exceeds archive limits",
    )
}

fn invalid_zip() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid manual draft ZIP directory",
    )
}

fn le16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn le64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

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
