//! Read portable drafts without extracting archive paths into the app's data directory.

use std::{collections::BTreeMap, fs, io, io::Read as _, path::Path};

use gentle_core::manual::{
    Draft,
    package::{Budget, MANIFEST, zip_directory},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::store;

pub(super) fn encode(draft: &Draft) -> io::Result<Vec<u8>> {
    let (manifest, captures) = store::document(draft)?;
    let mut budget = Budget::new(1 + captures.len()).ok_or_else(invalid)?;
    let mut archive = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, bytes) in std::iter::once((MANIFEST, manifest.as_slice()))
        .chain(captures.iter().map(|(name, png)| (name.as_str(), *png)))
    {
        use io::Write as _;
        budget
            .accept(name, bytes.len() as u64)
            .ok_or_else(invalid)?;
        archive.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        archive.write_all(bytes)?;
    }
    Ok(archive.finish()?.into_inner())
}

pub(super) fn read(path: &Path) -> io::Result<Draft> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        || !path.metadata()?.is_file()
    {
        return Err(invalid());
    }
    let mut source = fs::File::open(path)?;
    let directory = zip_directory(&mut source)?;
    let mut archive = ZipArchive::new(source)?;
    let mut budget = Budget::new(archive.len()).ok_or_else(invalid)?;
    if archive.len() != directory.len() || archive.has_duplicate_names() {
        return Err(invalid());
    }
    let mut entries = BTreeMap::new();
    for (index, (pos, raw)) in directory.into_iter().enumerate() {
        let file = archive.by_index_raw(index)?;
        let name = std::str::from_utf8(&raw).map_err(|_| invalid())?;
        if file.central_header_start() != pos
            || file.name_raw() != raw
            || file.name()?.as_bytes() != raw
            || !file.is_file()
            || file.encrypted()
            || file
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
        {
            return Err(invalid());
        }
        budget.accept(name, file.size()).ok_or_else(invalid)?;
        entries.insert(name.to_owned(), (index, file.size(), false));
    }
    archive.validate_header_consistency()?;
    let (index, size, _) = entries.remove(MANIFEST).ok_or_else(invalid)?;
    let mut read = |index, size: u64| -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        archive
            .by_index(index)?
            .take(size + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(invalid());
        }
        Ok(bytes)
    };
    let manifest = read(index, size)?;
    let draft = Draft::decode_unsaved_document(&manifest, |name, dimensions, limit| {
        let (index, size, used) = entries.get_mut(name)?;
        if *size > limit as u64 {
            return None;
        }
        let png = read(*index, *size).ok()?;
        if !store::valid_png(name, dimensions, &png) {
            return None;
        }
        *used = true;
        Some(png)
    })
    .ok_or_else(invalid)?;
    if entries.values().any(|(_, _, used)| !used) {
        return Err(invalid());
    }
    Ok(draft)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid manual draft package or size limit exceeded",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::manual::{
        Capture, MAX_DOCUMENT, MAX_PNG, Mark, Rectangle, package::MAX_ENTRIES,
    };
    use io::Write as _;

    fn draft() -> Draft {
        use image::ImageEncoder as _;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[42; 8], 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let mut draft = Draft::default();
        draft.edit_title("Shared draft".into());
        let region = Rectangle {
            x: 0.,
            y: 0.,
            width: 0.5,
            height: 1.,
        };
        let step = draft.append_step(
            "g1",
            "First".into(),
            Capture {
                png,
                dimensions: [2, 1],
                crop: Some(region),
                marks: vec![Mark::Rect(region)],
            },
        );
        draft.edit_step_text(&step, "First".into(), "Keep the original".into());
        assert!(draft.duplicate_step(&step, "g2").is_some());
        draft
    }

    #[test]
    fn draft_package_round_trip_preserves_store_bytes_and_uses_a_new_id() {
        let data = store::tests::TestDraftData::new();
        let path = data.0.join("draft.zip");
        let mut draft = draft();
        store::save(&data.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        draft.edit_title("Unsaved title".into());
        super::super::export::write_with_extension(&path, "zip", false, || encode(&draft)).unwrap();
        assert!(draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));
        assert_eq!(store::load(&data.0, &id).unwrap().title(), "Shared draft");
        let previous = fs::read(&path).unwrap();
        assert_eq!(
            super::super::export::write_with_extension(&path, "zip", false, || encode(
                &Draft::default()
            ))
            .unwrap_err()
            .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path).unwrap(), previous);
        let mut imported = read(&path).unwrap();
        assert!(imported.saved_id().is_none());
        store::import(&data.0, &mut imported, None).unwrap();
        let new_id = imported.saved_id().unwrap();
        assert_ne!(new_id, id);
        assert!(!imported.is_dirty());
        let folder = data.0.join("manual-drafts").join(new_id);
        let (manifest, assets) = store::document(&draft).unwrap();
        let mut archive = ZipArchive::new(io::Cursor::new(previous)).unwrap();
        assert_eq!(archive.len(), 2); // A duplicated step shares its PNG.
        for (name, expected) in std::iter::once((MANIFEST, manifest.as_slice()))
            .chain(assets.iter().map(|(name, png)| (name.as_str(), *png)))
        {
            let mut packaged = Vec::new();
            archive
                .by_name(name)
                .unwrap()
                .read_to_end(&mut packaged)
                .unwrap();
            assert_eq!(packaged, expected);
            assert_eq!(fs::read(folder.join(name)).unwrap(), expected);
        }
        assert_eq!(
            store::document(&store::load(&data.0, new_id).unwrap())
                .unwrap()
                .0,
            manifest
        );
    }

    #[test]
    fn rejects_bad_archives_without_changing_manual_drafts() {
        fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
            let mut writer = ZipWriter::new(io::Cursor::new(Vec::new()));
            for (name, bytes) in files {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap().into_inner()
        }
        fn headers(bytes: &[u8], index: usize) -> (usize, usize) {
            let mut archive = ZipArchive::new(io::Cursor::new(bytes)).unwrap();
            let file = archive.by_index_raw(index).unwrap();
            (
                file.header_start() as usize,
                file.central_header_start() as usize,
            )
        }
        fn declare_size(bytes: &mut [u8], (local, central): (usize, usize), size: usize) {
            let size = (size as u32).to_le_bytes();
            bytes[local + 22..local + 26].copy_from_slice(&size);
            bytes[central + 24..central + 28].copy_from_slice(&size);
        }
        let data = store::tests::TestDraftData::new();
        let mut baseline = Draft::default();
        baseline.edit_title("Unchanged".into());
        store::save(&data.0, &mut baseline).unwrap();
        let id = baseline.saved_id().unwrap();
        let root = data.0.join("manual-drafts");
        let manifest = root.join(id).join(MANIFEST);
        let original = fs::read(&manifest).unwrap();
        let path = data.0.join("untrusted.zip");
        let reject = |label, bytes: Vec<u8>| {
            fs::write(&path, bytes).unwrap();
            assert!(
                read(&path)
                    .and_then(|mut draft| store::import(&data.0, &mut draft, None))
                    .is_err(),
                "{label}"
            );
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "{label}");
            assert_eq!(fs::read(&manifest).unwrap(), original, "{label}");
            assert_eq!(store::load(&data.0, id).unwrap().title(), "Unchanged");
        };
        for name in [
            "dir/",
            "dir/draft.json",
            "../draft.json",
            "/draft.json",
            "C:\\draft.json",
            "unknown.txt",
        ] {
            reject(name, zip(&[(MANIFEST, &original), (name, b"")]));
        }
        let mut linked = ZipWriter::new(io::Cursor::new(Vec::new()));
        linked
            .add_symlink(MANIFEST, "other.json", SimpleFileOptions::default())
            .unwrap();
        reject("symlink", linked.finish().unwrap().into_inner());
        let mut encrypted = zip(&[(MANIFEST, &original)]);
        let (local, central) = headers(&encrypted, 0);
        encrypted[local + 6] |= 1;
        encrypted[central + 8] |= 1;
        reject("encrypted", encrypted);
        let mut duplicate = zip(&[(MANIFEST, &original), ("other.json", &original)]);
        let (local, central) = headers(&duplicate, 1);
        duplicate[local + 30..local + 40].copy_from_slice(MANIFEST.as_bytes());
        duplicate[central + 46..central + 56].copy_from_slice(MANIFEST.as_bytes());
        reject("duplicate", duplicate);
        let names: Vec<_> = (0..MAX_ENTRIES)
            .map(|i| format!("capture-{i:064x}.png"))
            .collect();
        let mut entries = vec![(MANIFEST, original.as_slice())];
        entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
        reject("too many entries", zip(&entries));
        let mut oversized = zip(&[(MANIFEST, &original)]);
        let offset = headers(&oversized, 0);
        declare_size(&mut oversized, offset, MAX_DOCUMENT + 1);
        reject("oversized manifest", oversized);
        let capture = &names[0];
        let mut oversized = zip(&[(MANIFEST, &original), (capture, b"")]);
        let offset = headers(&oversized, 1);
        declare_size(&mut oversized, offset, MAX_PNG + 1);
        reject("oversized PNG", oversized);
        let mut aggregate = zip(&entries[..=8]);
        let offsets: Vec<_> = (1..=8).map(|i| headers(&aggregate, i)).collect();
        for offset in offsets {
            declare_size(&mut aggregate, offset, MAX_PNG);
        }
        reject("over aggregate limit", aggregate);
        reject("invalid document", zip(&[(MANIFEST, b"{}")]));
        let missing_data = data.0.join("missing-data");
        let error = read(&path)
            .and_then(|mut draft| store::import(&missing_data, &mut draft, None))
            .expect_err("invalid package was imported into a new data directory");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "Invalid manual draft package or size limit exceeded"
        );
        assert!(!missing_data.exists());
        reject("missing document", zip(&[(capture, b"")]));
        let draft = draft();
        let (_, images) = store::document(&draft).unwrap();
        let png = *images.values().next().unwrap();
        let document = draft.encode_document(|_| capture.to_owned()).unwrap();
        reject("missing capture", zip(&[(MANIFEST, &document)]));
        reject(
            "unreferenced capture",
            zip(&[(MANIFEST, &original), (capture, png)]),
        );
        reject(
            "hash mismatch",
            zip(&[(MANIFEST, &document), (capture, png)]),
        );
        let mut broken = png.to_vec();
        broken.truncate(32);
        let name = store::capture_filename(&broken);
        let document = draft.encode_document(|_| name.clone()).unwrap();
        reject(
            "matching hash but invalid PNG",
            zip(&[(MANIFEST, &document), (&name, &broken)]),
        );
    }

    #[test]
    fn rejects_oversized_zip_metadata_before_indexing() {
        let data = store::tests::TestDraftData::new();
        let mut baseline = Draft::default();
        store::save(&data.0, &mut baseline).unwrap();
        let root = data.0.join("manual-drafts");
        let manifest = root.join(baseline.saved_id().unwrap()).join(MANIFEST);
        let original = fs::read(&manifest).unwrap();
        let path = data.0.join("untrusted.zip");
        let valid = encode(&Draft::default()).unwrap();
        let end = valid.len() - 22;
        assert_eq!(&valid[end..end + 4], b"PK\x05\x06");
        let count = (MAX_ENTRIES + 1) as u16;
        let mut too_many = valid.clone();
        too_many[end + 8..end + 10].copy_from_slice(&count.to_le_bytes());
        too_many[end + 10..end + 12].copy_from_slice(&count.to_le_bytes());
        let mut too_large = valid.clone();
        too_large[end + 12..end + 16].copy_from_slice(&(8_u32 * 1024 * 1024).to_le_bytes());
        let mut zip64 = valid[..end].to_vec();
        zip64.extend_from_slice(b"PK\x06\x06");
        zip64.extend_from_slice(&44_u64.to_le_bytes());
        zip64.extend_from_slice(&[45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for value in [
            u64::from(count),
            u64::from(count),
            u64::from(u32::from_le_bytes(
                valid[end + 12..end + 16].try_into().unwrap(),
            )),
            u64::from(u32::from_le_bytes(
                valid[end + 16..end + 20].try_into().unwrap(),
            )),
        ] {
            zip64.extend_from_slice(&value.to_le_bytes());
        }
        zip64.extend_from_slice(b"PK\x06\x07\0\0\0\0");
        zip64.extend_from_slice(&(end as u64).to_le_bytes());
        zip64.extend_from_slice(&1_u32.to_le_bytes());
        zip64.extend_from_slice(&valid[end..]);
        let mut valid_zip64 = zip64.clone();
        valid_zip64[end + 24..end + 40]
            .copy_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        fs::write(&path, &valid_zip64).unwrap();
        assert!(read(&path).unwrap().saved_id().is_none());
        let mut too_large64 = valid_zip64;
        too_large64[end + 40..end + 48].copy_from_slice(&(8_u64 * 1024 * 1024).to_le_bytes());
        for (label, bytes, len) in [
            ("classic count", &too_many, None),
            ("ZIP64 count", &zip64, None),
            ("directory size", &too_large, None),
            ("ZIP64 directory size", &too_large64, None),
            ("file size", &valid, Some(265 * 1024 * 1024)),
        ] {
            fs::write(&path, bytes).unwrap();
            if let Some(len) = len {
                fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(len)
                    .unwrap();
            }
            let error = read(&path)
                .and_then(|mut draft| store::import(&data.0, &mut draft, None))
                .expect_err(label);
            assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "{label}");
            assert_eq!(fs::read(&manifest).unwrap(), original, "{label}");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{label}");
            // This error comes from preflight; the fixtures need not be indexable.
            assert_eq!(
                error.to_string(),
                "Manual draft ZIP exceeds archive limits",
                "{label}"
            );
        }
    }

    #[test]
    fn rejects_zip_unicode_path_that_disagrees_with_raw_name() {
        let data = store::tests::TestDraftData::new();
        let path = data.0.join("untrusted.zip");
        for (raw, resolved) in [(MANIFEST, "other.json"), ("other.json", MANIFEST)] {
            let mut bytes = encode(&Draft::default()).unwrap();
            let end = bytes.len() - 22;
            let central =
                u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize;
            assert_eq!(&bytes[central..central + 4], b"PK\x01\x02");
            assert_eq!(&bytes[central + 30..central + 32], &[0, 0]);
            assert_eq!(end, central + 46 + raw.len());
            bytes[central + 46..end].copy_from_slice(raw.as_bytes());
            let mut crc = flate2::Crc::new();
            crc.update(raw.as_bytes());
            let mut extra = vec![0x75, 0x70, 15, 0, 1]; // Info-ZIP Unicode Path extra field.
            extra.extend_from_slice(&crc.sum().to_le_bytes());
            extra.extend_from_slice(resolved.as_bytes());
            bytes[central + 30..central + 32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
            let size = (end - central + extra.len()) as u32;
            bytes[end + 12..end + 16].copy_from_slice(&size.to_le_bytes());
            bytes.splice(end..end, extra.iter().copied());
            // Match the local and central metadata so the alternate name,
            // not a disagreement between headers, is the problem.
            assert_eq!(&bytes[..4], b"PK\x03\x04");
            assert_eq!(&bytes[28..30], &[0, 0]);
            let local_end = 30 + raw.len();
            bytes[30..local_end].copy_from_slice(raw.as_bytes());
            bytes[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
            let end = end + extra.len();
            let offset = (central + extra.len()) as u32;
            bytes[end + 16..end + 20].copy_from_slice(&offset.to_le_bytes());
            let extra_len = extra.len();
            bytes.splice(local_end..local_end, extra);
            let mut zip = ZipArchive::new(io::Cursor::new(&bytes)).unwrap();
            let file = zip.by_index_raw(0).unwrap();
            assert_eq!(file.name().unwrap(), resolved);
            assert_eq!(
                &bytes[central + extra_len + 46..central + extra_len + 46 + raw.len()],
                raw.as_bytes()
            );
            fs::write(&path, &bytes).unwrap();

            let result = read(&path).and_then(|mut draft| store::import(&data.0, &mut draft, None));
            let error = result.expect_err("alternate ZIP name was accepted");
            assert!(!data.0.join("manual-drafts").exists());
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(
                error.to_string(),
                "Invalid manual draft package or size limit exceeded"
            );
        }
    }

    #[test]
    fn a_failed_save_before_switching_rolls_back_the_import() {
        let data = store::tests::TestDraftData::new();
        let mut current = Draft::default();
        current.mark_saved("a".repeat(43)); // Its saved folder is missing.
        current.edit_title("Keep edits".into());
        let mut imported = draft();
        assert!(store::import(&data.0, &mut imported, Some(&mut current)).is_err());
        assert!(!data.0.join("manual-drafts").exists());
        assert!(imported.saved_id().is_none());
        assert_eq!(current.title(), "Keep edits");
        assert!(current.is_dirty());
    }
}
