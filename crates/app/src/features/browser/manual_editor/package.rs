//! Read portable drafts without extracting archive paths into the app's data directory.

use std::{collections::BTreeMap, fs, io, io::Read as _, path::Path};

use gentle_core::manual::{
    Draft,
    package::{Budget, MANIFEST},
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
    let mut archive = ZipArchive::new(fs::File::open(path)?)?;
    let mut budget = Budget::new(archive.len()).ok_or_else(invalid)?;
    if archive.has_duplicate_names() {
        return Err(invalid());
    }
    let mut entries = BTreeMap::new();
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index)?;
        let name = std::str::from_utf8(file.name_raw()).map_err(|_| invalid())?;
        if !file.is_file()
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
