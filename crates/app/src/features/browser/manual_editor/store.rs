//! App-owned draft folders. The manifest commits the set of original PNGs.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use gentle_core::manual::{Draft, MAX_DOCUMENT, package::MANIFEST};
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};
use sha2::{Digest as _, Sha256};

use super::super::manual::new_grant as random_token;

type OriginalPngs<'a> = BTreeMap<String, &'a [u8]>;

pub(super) fn document(draft: &Draft) -> io::Result<(Vec<u8>, OriginalPngs<'_>)> {
    let mut images = BTreeMap::new();
    let manifest = draft
        .encode_document(|capture| {
            let name = capture_filename(&capture.png);
            images.insert(name.clone(), capture.png.as_slice());
            name
        })
        .ok_or_else(|| invalid("Invalid draft or draft exceeds storage limits"))?;
    Ok((manifest, images))
}

pub(super) fn save(data: &Path, draft: &mut Draft) -> io::Result<()> {
    draft.mark_saved(with_created_directories(|created| {
        publish(data, draft, created)
    })?);
    Ok(())
}

pub(super) fn import(
    data: &Path,
    draft: &mut Draft,
    current: Option<&mut Draft>,
) -> io::Result<()> {
    if draft.saved_id().is_some() {
        return Err(invalid("Imported draft already has a saved ID"));
    }
    with_created_directories(|created| {
        let id = publish(data, draft, created)?;
        if let Some(current) = current {
            match publish(data, current, created) {
                Ok(current_id) => current.mark_saved(current_id),
                Err(mut error) => {
                    let target = data.join("manual-drafts").join(&id);
                    report_cleanup(&mut error, &target, fs::remove_dir_all(&target));
                    return Err(error);
                }
            }
        }
        draft.mark_saved(id);
        Ok(())
    })
}

fn with_created_directories<T>(
    run: impl FnOnce(&mut Vec<PathBuf>) -> io::Result<T>,
) -> io::Result<T> {
    let mut created = Vec::new();
    run(&mut created).map_err(|mut error| {
        for path in created.iter().rev() {
            report_cleanup(&mut error, path, fs::remove_dir(path));
        }
        error
    })
}

fn create_directories(path: &Path, created: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut result = fs::create_dir(path);
    if result
        .as_ref()
        .is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
        && let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
    {
        create_directories(parent, created)?;
        result = fs::create_dir(path);
    }
    match result {
        Ok(()) => {
            created.push(path.to_owned());
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists && fs::metadata(path)?.is_dir() => {
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn report_cleanup(error: &mut io::Error, path: &Path, result: io::Result<()>) {
    if let Err(cleanup) = result
        && cleanup.kind() != io::ErrorKind::NotFound
    {
        *error = io::Error::new(
            error.kind(),
            format!("{error}; could not roll back {}: {cleanup}", path.display()),
        );
    }
}

fn publish(data: &Path, draft: &Draft, created: &mut Vec<PathBuf>) -> io::Result<String> {
    let (manifest, images) = document(draft)?;
    let nonce =
        random_token().ok_or_else(|| io::Error::other("Could not generate a draft token"))?;
    let id = draft.saved_id().unwrap_or(&nonce).to_owned();
    if !valid_id(&id) {
        return Err(invalid("Invalid draft ID"));
    }
    let root = data.join("manual-drafts");
    create_directories(&root, created)?;
    require_directory(&root)?;
    let target = root.join(&id);
    let staged = root.join(format!(".{nonce}.tmp"));
    fs::create_dir(&staged)?;
    let mut added = Vec::new();
    let result = (|| {
        write(&staged.join(MANIFEST), &manifest)?;
        if draft.saved_id().is_none() {
            match fs::symlink_metadata(&target) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
                Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            }
            for (file, png) in images {
                write(&staged.join(file), png)?;
            }
            return fs::rename(&staged, &target);
        }
        require_directory(&target)?;
        for (file, png) in images {
            let dest = target.join(&file);
            match fs::symlink_metadata(&dest) {
                Ok(meta) if meta.is_file() && meta.len() == png.len() as u64 => {
                    let mut existing = Vec::new();
                    fs::File::open(&dest)?
                        .take(png.len() as u64 + 1)
                        .read_to_end(&mut existing)?;
                    if existing != png {
                        return Err(invalid("Stored capture bytes do not match its name"));
                    }
                }
                Ok(_) => return Err(invalid("Invalid stored capture file")),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    let temp = staged.join(file);
                    write(&temp, png)?;
                    fs::rename(temp, &dest)?;
                    added.push(dest);
                }
                Err(err) => return Err(err),
            }
        }
        // Like workspaces.json, publish the metadata by renaming a temporary
        // file, after its referenced immutable assets are all present.
        fs::rename(staged.join(MANIFEST), target.join(MANIFEST))
    })();
    match result {
        Err(mut error) => {
            for path in added {
                report_cleanup(&mut error, &path, fs::remove_file(&path));
            }
            report_cleanup(&mut error, &staged, fs::remove_dir_all(&staged));
            Err(error)
        }
        Ok(()) => {
            if draft.saved_id().is_some() {
                let _ = fs::remove_dir(&staged);
            }
            Ok(id)
        }
    }
}

pub(super) fn load(data: &Path, id: &str) -> io::Result<Draft> {
    let root = data.join("manual-drafts");
    require_directory(&root)?;
    read_draft(&root.canonicalize()?, id).map(|(draft, _)| draft)
}

pub(super) struct SavedDraft {
    pub id: String,
    pub title: String,
    pub saved_at: SystemTime,
}

pub(super) fn list(data: &Path) -> io::Result<Vec<SavedDraft>> {
    let root = data.join("manual-drafts");
    match require_directory(&root) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    }
    let root = root.canonicalize()?;
    let mut drafts: Vec<_> = fs::read_dir(&root)?
        .filter_map(|entry| {
            let id = entry.ok()?.file_name().into_string().ok()?;
            let (draft, saved_at) = read_draft(&root, &id).ok()?;
            Some(SavedDraft {
                id,
                title: draft.title().into(),
                saved_at,
            })
        })
        .collect();
    drafts.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then_with(|| a.id.cmp(&b.id)));
    Ok(drafts)
}

fn read_draft(root: &Path, id: &str) -> io::Result<(Draft, SystemTime)> {
    if !valid_id(id) {
        return Err(invalid("Invalid draft ID"));
    }
    let folder = root.join(id);
    require_directory(&folder)?;
    if folder.canonicalize()? != folder {
        return Err(invalid("Invalid manual drafts folder"));
    }
    let (manifest, saved_at) = read_file(&folder.join(MANIFEST), MAX_DOCUMENT)?;
    let draft = Draft::decode_document(id.to_owned(), &manifest, |name, dimensions, limit| {
        let (png, _) = read_file(&folder.join(name), limit).ok()?;
        valid_png(name, dimensions, &png).then_some(png)
    })
    .ok_or_else(|| invalid("Invalid manual draft or capture"))?;
    Ok((draft, saved_at))
}

fn read_file(path: &Path, limit: usize) -> io::Result<(Vec<u8>, SystemTime)> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > limit as u64 || path.canonicalize()? != path {
        return Err(invalid("Invalid manual draft file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Manual draft file exceeds storage limits"));
    }
    Ok((bytes, meta.modified()?))
}

fn valid_id(id: &str) -> bool {
    id.len() == 43
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) fn valid_png(name: &str, dimensions: [u32; 2], png: &[u8]) -> bool {
    if capture_filename(png) != name {
        return false;
    }
    let Ok(decoder) =
        ImageReader::with_format(io::Cursor::new(png), ImageFormat::Png).into_decoder()
    else {
        return false;
    };
    decoder.dimensions() == (dimensions[0], dimensions[1])
        && DynamicImage::from_decoder(decoder).is_ok()
}

pub(super) fn capture_filename(png: &[u8]) -> String {
    let hash: String = Sha256::digest(png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("capture-{hash}.png")
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn require_directory(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(invalid("Invalid manual drafts folder"))
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use gentle_core::manual::{Capture, Mark, Pairing, Rectangle};

    #[test]
    fn failed_import_and_save_remove_new_data_directories() {
        let temp = TestDraftData::new();
        let parent = temp.0.join("missing");
        let data = parent.join("data");
        let mut incoming = Draft::default();
        incoming.edit_title("Imported".into());
        let mut current = Draft::default();
        let id = "a".repeat(43);
        current.mark_saved(id.clone()); // Its saved folder does not exist.
        current.edit_title("Keep edits".into());
        let error = import(&data, &mut incoming, Some(&mut current)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!data.exists());
        assert!(!parent.exists());
        assert!(incoming.saved_id().is_none());
        assert!(incoming.is_dirty());
        assert_eq!(current.saved_id(), Some(id.as_str()));
        assert!(current.is_dirty());
        assert_eq!(current.title(), "Keep edits");

        let error = save(&data, &mut current).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!data.exists());
        assert!(!parent.exists());
        assert!(temp.0.is_dir());
        assert_eq!(current.saved_id(), Some(id.as_str()));
        assert!(current.is_dirty());
    }

    pub(in crate::features) struct TestDraftData(pub PathBuf);

    impl gpui_kit::Global for TestDraftData {}

    impl TestDraftData {
        pub(in crate::features) fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("manual-store-{}", random_token().unwrap()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDraftData {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    use TestDraftData as Temp;

    #[test]
    fn manual_store_round_trips_added_captures_and_exports_them() {
        let dir = Temp::new();
        let mut draft = Draft::default();
        save(&dir.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        let folder = dir.0.join("manual-drafts").join(&id);
        let mut after = None;
        for (index, format) in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP]
            .into_iter()
            .enumerate()
        {
            let path = dir.0.join(format!("source-{index}"));
            let mut encoded = io::Cursor::new(Vec::new());
            let image = image::RgbImage::from_pixel(2, 3, image::Rgb([index as u8 * 50, 77, 93]));
            image.write_to(&mut encoded, format).unwrap();
            fs::write(&path, encoded.into_inner()).unwrap();
            let capture = super::super::read_capture(&path).unwrap();
            assert_eq!(capture.dimensions, [2, 3]);
            assert!(capture.png.starts_with(b"\x89PNG\r\n\x1a\n"));
            let name = capture_filename(&capture.png);
            assert!(!folder.join(&name).exists());
            let key = format!("g{}", index + 1);
            let png = capture.png.clone();
            after = draft.add_capture(after.as_deref(), &key, capture);
            assert_eq!(after.as_deref(), Some(format!("step-{key}").as_str()));
            assert!(draft.edit_step_text(
                after.as_deref().unwrap(),
                format!("Capture {index}"),
                "Notes".into()
            ));
            assert_eq!(load(&dir.0, &id).unwrap().steps().len(), index);
            save(&dir.0, &mut draft).unwrap();
            assert_eq!(fs::read(folder.join(name)).unwrap(), png);
            let reopened = load(&dir.0, &id).unwrap();
            assert!(!reopened.is_dirty());
            assert_eq!(reopened.steps().len(), index + 1);
            let step = &reopened.steps()[index];
            assert_eq!(step.pairing, Pairing::UserConfirmed);
            assert_eq!(step.instruction, format!("Capture {index}"));
            assert_eq!(step.notes, "Notes");
            assert_eq!(step.capture.as_ref().unwrap().png, png);
            assert!(
                gentle_core::manual::export::markdown(&reopened).contains(&format!(
                    "![Step {}](images/step-{}.png)",
                    index + 1,
                    index + 1
                ),)
            );
        }
    }

    #[test]
    fn manual_store_saves_and_exports_the_replacement_image() {
        let dir = Temp::new();
        let capture_from_file = |name, pixel, format| {
            let path = dir.0.join(name);
            let mut encoded = io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(8, 4, image::Rgb(pixel))
                .write_to(&mut encoded, format)
                .unwrap();
            fs::write(&path, encoded.into_inner()).unwrap();
            super::super::read_capture(&path).unwrap()
        };
        let mut old = capture_from_file("old.png", [255, 0, 0], ImageFormat::Png);
        let unchanged = super::super::read_capture(&dir.0.join("old.png")).unwrap();
        let crop = Rectangle {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        old.crop = Some(crop);
        old.marks = vec![Mark::Rect(crop)];
        let mut draft = Draft::default();
        let step = draft.append_step("g1", "Replace me".into(), old);
        let sibling_png = unchanged.png.clone();
        draft.append_step("g2", "Keep me".into(), unchanged);
        save(&dir.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        let replacement = capture_from_file("new.jpeg", [0, 255, 0], ImageFormat::Jpeg);
        let png = replacement.png.clone();
        assert!(draft.replace_capture(&step, replacement));
        assert_eq!(
            load(&dir.0, &id).unwrap().steps()[0]
                .capture
                .as_ref()
                .unwrap()
                .crop,
            Some(crop)
        );
        let export = dir.0.join("export");
        fs::create_dir(&export).unwrap();
        super::super::export::write(&export, &draft).unwrap();
        let exported = image::open(export.join("images/step-1.png"))
            .unwrap()
            .to_rgb8();
        assert_eq!(exported, image::load_from_memory(&png).unwrap().to_rgb8());
        save(&dir.0, &mut draft).unwrap();
        let reopened = load(&dir.0, &id).unwrap();
        let step = &reopened.steps()[0];
        let saved = step.capture.as_ref().unwrap();
        assert_eq!(saved.png, png);
        assert!(saved.crop.is_none());
        assert!(saved.marks.is_empty());
        assert_eq!(step.pairing, Pairing::UserConfirmed);
        assert_eq!(
            reopened.steps()[1].capture.as_ref().unwrap().png,
            sibling_png
        );
    }

    #[test]
    fn manual_store_saves_original_png_and_updates_one_draft_only_on_save() {
        let dir = Temp::new();
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31,
            0, 3, 3, 2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let mark = Rectangle {
            x: 0.1,
            y: 0.2,
            width: 0.3,
            height: 0.4,
        };
        let mut draft = Draft::default();
        draft.edit_title("Setup".into());
        draft
            .create_process("Setup".into(), "Start here".into())
            .unwrap();
        let step = draft.append_step(
            "g1",
            "Click Next".into(),
            Capture {
                png: png.to_vec(),
                dimensions: [1, 1],
                crop: None,
                marks: vec![Mark::Rect(mark)],
            },
        );
        draft.append_pending_step("g47", "Needs review".into(), None);
        assert!(draft.edit_step_text(&step, "Select Next".into(), "First page".into()));
        assert!(draft.is_dirty());
        assert!(draft.saved_id().is_none());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
        save(&dir.0, &mut draft).unwrap();
        assert!(!draft.is_dirty());
        let saved_id = draft.saved_id().unwrap().to_owned();
        let root = dir.0.join("manual-drafts");
        let folder = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
        let manifest = || {
            serde_json::from_slice::<serde_json::Value>(
                &fs::read(folder.join("draft.json")).unwrap(),
            )
            .unwrap()
        };
        let json = manifest();
        let image = json["steps"][0]["capture"]["file"].as_str().unwrap();
        assert_eq!(fs::read(folder.join(image)).unwrap(), png);
        assert_eq!(
            folder.file_name().unwrap().to_str(),
            Some(saved_id.as_str())
        );
        assert_eq!(json["version"], 2);
        assert_eq!(json["title"], "Setup");
        assert_eq!(json["processes"][0]["description"], "Start here");
        assert_eq!(json["steps"][0]["id"], step);
        assert_eq!(json["steps"][0]["instruction"], "Select Next");
        assert_eq!(json["steps"][0]["notes"], "First page");
        assert_eq!(json["steps"][0]["pairing"], "confirmed");
        assert_eq!(
            json["steps"][0]["capture"]["dimensions"],
            serde_json::json!([1, 1])
        );
        assert_eq!(json["steps"][1]["pairing"], "pending");
        assert!(json["steps"][1]["capture"].is_null());
        let mut annotated = json.clone();
        let crop = serde_json::json!({"x":0.1,"y":0.2,"w":0.8,"h":0.7});
        let marks = serde_json::json!([
            {"kind":"rect","x":0.1,"y":0.2,"w":0.3,"h":0.4},
            {"kind":"arrow","from":[0.0,0.0],"to":[1.0,1.0]}
        ]);
        annotated["steps"][0]["capture"]["crop"] = crop;
        annotated["steps"][0]["capture"]["marks"] = marks;
        let path = folder.join(MANIFEST);
        for (field, invalid) in [
            ("crop", serde_json::json!({"x":0,"y":0,"w":1,"h":1.1})),
            ("crop", serde_json::json!({"x":1,"y":0,"w":1e-16,"h":1})),
            ("crop", serde_json::json!({"x":0,"y":1,"w":1,"h":1e-16})),
            (
                "marks",
                serde_json::json!([{"kind":"rect","x":1,"y":0,"w":1e-16,"h":1}]),
            ),
            (
                "marks",
                serde_json::json!([{"kind":"rect","x":0,"y":1,"w":1,"h":1e-16}]),
            ),
            (
                "marks",
                serde_json::json!([{"kind":"rect","x":0.9,"y":0,"w":0.2,"h":1}]),
            ),
            (
                "marks",
                serde_json::json!([{"kind":"arrow","from":[0,0],"to":[1,1.1]}]),
            ),
            (
                "marks",
                serde_json::json!([{"kind":"ellipse","x":0,"y":0,"w":1,"h":1}]),
            ),
        ] {
            let mut invalid_doc = annotated.clone();
            invalid_doc["steps"][0]["capture"][field] = invalid;
            fs::write(&path, serde_json::to_vec(&invalid_doc).unwrap()).unwrap();
            assert_eq!(
                load(&dir.0, &saved_id).err().unwrap().kind(),
                io::ErrorKind::InvalidData
            );
        }
        fs::write(&path, serde_json::to_vec(&annotated).unwrap()).unwrap();
        let mut reopened = load(&dir.0, &saved_id).unwrap();
        save(&dir.0, &mut reopened).unwrap();
        assert_eq!(manifest(), annotated);
        assert_eq!(fs::read(folder.join(image)).unwrap(), png);
        fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let mut draft = load(&dir.0, &saved_id).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(saved_id.as_str()));
        assert_eq!(draft.title(), "Setup");
        assert_eq!(draft.processes()[0].description, "Start here");
        let [first, pending] = draft.steps() else {
            panic!("expected two steps")
        };
        assert_eq!(first.id, step);
        assert_eq!(
            (&*first.instruction, &*first.notes),
            ("Select Next", "First page")
        );
        assert_eq!(first.pairing, Pairing::Confirmed);
        let capture = first.capture.as_ref().unwrap();
        assert_eq!(capture.png, png);
        assert_eq!(capture.dimensions, [1, 1]);
        assert_eq!(capture.marks, [Mark::Rect(mark)]);
        assert_eq!(pending.id, "step-g47");
        assert_eq!(pending.instruction, "Needs review");
        assert_eq!(pending.pairing, Pairing::Pending);
        assert!(pending.capture.is_none());
        let capture = Capture {
            png: png.to_vec(),
            dimensions: [1, 1],
            crop: None,
            marks: vec![],
        };
        assert_eq!(
            draft.append_step("g48", "Continue".into(), capture),
            "step-g48"
        );
        draft.edit_title("Updated".into());
        assert!(draft.is_dirty());
        assert_eq!(manifest(), json);
        save(&dir.0, &mut draft).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(saved_id.as_str()));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        assert_eq!(manifest()["title"], "Updated");
    }

    #[test]
    fn manual_store_reopens_v2_with_or_without_a_step_high_water_mark() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let mut manifest = serde_json::json!({
            "version": 2, "title": "Cover",
            "processes": [{"id": 1, "title": "First", "description": ""}],
            "steps": [{"id": "step-g47", "process_id": 1, "instruction": "Open",
                       "notes": "", "pairing": "pending"}]
        });
        for high_water in [None, Some(91)] {
            if let Some(number) = high_water {
                manifest["last_step_number"] = number.into();
            }
            let bytes = serde_json::to_vec(&manifest).unwrap();
            fs::write(&path, &bytes).unwrap();

            let reopened = load(&dir.0, &id).unwrap();
            assert_eq!(reopened.saved_id(), Some(id.as_str()));
            assert_eq!(reopened.last_step_number(), high_water.unwrap_or(47));
            assert_eq!(reopened.processes().len(), 1);
            assert_eq!(reopened.steps()[0].id, "step-g47");
            assert!(!reopened.is_dirty());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn manual_store_resaves_a_v2_draft_with_a_two_mib_description() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let description = "x".repeat(2 * 1024 * 1024);
        let mut manifest = serde_json::json!({
            "version": 2, "title": "A", "processes": [
                {"id": 1, "title": "First", "description": description},
                {"id": 2, "title": "Second", "description": ""}
            ], "steps": []
        });
        let original = serde_json::to_vec(&manifest).unwrap();
        assert!(original.len() < MAX_DOCUMENT);
        fs::write(&path, &original).unwrap();

        let mut draft = load(&dir.0, &id).unwrap();
        assert_eq!(draft.title(), "A");
        assert!(!draft.is_dirty());
        draft.edit_title("B".into());
        assert!(draft.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), original);
        save(&dir.0, &mut draft).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));

        manifest["title"] = "B".into();
        let saved = fs::read(&path).unwrap();
        assert_eq!(saved.len(), original.len());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
            manifest
        );
        let reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.saved_id(), Some(id.as_str()));
        assert!(!reopened.is_dirty());
        assert_eq!(
            reopened.encode_document(|_| panic!("unexpected capture")),
            Some(saved)
        );
    }

    #[test]
    fn manual_store_rejects_v2_that_only_fits_before_serialization() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let mut manifest = serde_json::json!({
            "version": 2, "title": "A", "processes": [
                {"id": 1, "title": "First", "description": ""}
            ], "steps": [
                {"id": "step-g1", "process_id": 1, "instruction": "Open", "notes": "", "pairing": "pending"}
            ]
        });
        let empty_len = serde_json::to_vec(&manifest).unwrap().len();
        // This file fits on disk only because its step omits `"capture":null`.
        manifest["processes"][0]["description"] = "x".repeat(MAX_DOCUMENT - empty_len).into();
        let original = serde_json::to_vec(&manifest).unwrap();
        assert_eq!(original.len(), MAX_DOCUMENT);
        fs::write(&path, &original).unwrap();
        let err = load(&dir.0, &id)
            .err()
            .expect("cannot be saved within the bound");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "Invalid manual draft or capture");
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn manual_store_upgrades_near_limit_v1_after_an_edit() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let notes = "x".repeat(935);
        let steps: Vec<_> = (1..=1024)
            .map(|number| {
                serde_json::json!({
                    "id": format!("step-g{number}"), "instruction": "Open",
                    "notes": notes, "pairing": "pending", "capture": null
                })
            })
            .collect();
        let v1 = serde_json::json!({
            "version": 1, "title": "Setup", "intro": "Overview", "steps": steps
        });
        let bytes = serde_json::to_vec(&v1).unwrap();
        assert_eq!(bytes.len(), 1_045_479);
        fs::write(&path, &bytes).unwrap();

        let mut draft = load(&dir.0, &id).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        draft.edit_title("Start".into());
        assert!(draft.is_dirty());
        save(&dir.0, &mut draft).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));

        let saved = fs::read(&path).unwrap();
        assert_eq!(saved.len(), 1_060_884);
        let v2: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(v2["version"], 2);
        assert_eq!(v2["title"], "Start");
        assert_eq!(
            v2["processes"],
            serde_json::json!([{"id": 1, "title": "Setup", "description": "Overview"}])
        );
        let mut original_steps = v1["steps"].clone();
        for step in original_steps.as_array_mut().unwrap() {
            step["process_id"] = 1.into();
        }
        assert_eq!(v2["steps"], original_steps);
        let reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.saved_id(), Some(id.as_str()));
        assert_eq!(reopened.last_step_number(), 1024);
        assert!(!reopened.is_dirty());
        assert_eq!(
            reopened.encode_document(|_| panic!("unexpected capture")),
            Some(saved)
        );
    }

    #[test]
    fn manual_store_upgrades_v1_with_the_largest_accepted_cover_title() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let empty = br#"{"version":1,"title":"","intro":"","steps":[]}"#;
        let title = "x".repeat(1024 * 1024 - empty.len());
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": 1, "title": title, "intro": "", "steps": []
        }))
        .unwrap();
        assert_eq!(bytes.len(), 1024 * 1024);
        let mut oversized = bytes.clone();
        oversized.push(b' ');
        fs::write(&path, oversized).unwrap();
        assert_eq!(
            load(&dir.0, &id).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        fs::write(&path, &bytes).unwrap();

        let mut draft = load(&dir.0, &id).unwrap();
        assert_eq!(draft.title(), title);
        draft.edit_title(format!("A{}", &title[1..]));
        save(&dir.0, &mut draft).unwrap();
        let reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.title(), draft.title());
        assert_eq!(reopened.processes()[0].title, title);
        assert!(!reopened.is_dirty());
    }

    #[test]
    fn manual_store_rejects_v2_with_more_than_1024_processes() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let mut processes: Vec<_> = (1..=1024)
            .map(|id| serde_json::json!({"id": id, "title": "", "description": ""}))
            .collect();
        let manifest = |processes: &[_]| {
            serde_json::to_vec(&serde_json::json!({
                "version": 2, "title": "Cover", "processes": processes, "steps": []
            }))
            .unwrap()
        };
        fs::write(&path, manifest(&processes)).unwrap();
        let mut draft = load(&dir.0, &id).unwrap();
        assert_eq!(draft.processes().len(), 1024);
        save(&dir.0, &mut draft).unwrap();

        processes.push(serde_json::json!({"id": 1025, "title": "", "description": ""}));
        let rejected = manifest(&processes);
        fs::write(&path, &rejected).unwrap();
        assert!(load(&dir.0, &id).is_err());
        assert_eq!(fs::read(&path).unwrap(), rejected);
    }

    #[test]
    fn manual_store_upgrades_v1_only_on_explicit_save() {
        let dir = Temp::new();
        let id = "v".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let mut png = io::Cursor::new(Vec::new());
        image::GrayImage::new(1, 1)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let image = capture_filename(&png);
        fs::write(folder.join(&image), &png).unwrap();
        let v1 = serde_json::json!({"version":1,"title":"Cover","intro":"Old intro","steps":[
            {"id":"step-g47","instruction":"Open","notes":"Keep this","pairing":"confirmed",
             "capture":{"file":image,"dimensions":[1,1],"crop":{"x":0.0,"y":0.0,"w":0.5,"h":1.0},
                        "marks":[{"kind":"arrow","from":[0.0,0.0],"to":[0.5,1.0]}]}},
            {"id":"step-g3","instruction":"Review","notes":"","pairing":"pending"}
        ]});
        let bytes = serde_json::to_vec_pretty(&v1).unwrap();
        fs::write(&path, &bytes).unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let listed = list(&dir.0).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((&listed[0].id, listed[0].title.as_str()), (&id, "Cover"));
        let mut draft = load(&dir.0, &id).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));
        assert_eq!(draft.last_step_number(), 47);
        let [process] = draft.processes() else {
            panic!("expected a single imported process")
        };
        assert_eq!(
            (process.title.as_str(), process.description.as_str()),
            ("Cover", "Old intro")
        );
        assert_eq!(
            gentle_core::manual::export::markdown(&draft)
                .matches("Old intro")
                .count(),
            1
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        save(&dir.0, &mut draft).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));
        let mut v2: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(v2["version"], 2);
        assert_eq!(v2["title"], "Cover");
        assert!(v2.get("intro").is_none());
        assert_eq!(
            v2["processes"],
            serde_json::json!([
                {"id":1,"title":"Cover","description":"Old intro"}
            ])
        );
        for step in v2["steps"].as_array_mut().unwrap() {
            assert_eq!(
                step.as_object_mut().unwrap().remove("process_id").unwrap(),
                1
            );
        }
        let mut original_steps = v1["steps"].clone();
        original_steps[1]["capture"] = serde_json::Value::Null;
        assert_eq!(v2["steps"], original_steps);
        assert_eq!(fs::read(folder.join(image)).unwrap(), png);
        let reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.last_step_number(), 47);
        assert!(!reopened.is_dirty());
    }

    #[test]
    fn manual_store_round_trips_interleaved_process_steps() {
        let dir = Temp::new();
        let id = "p".repeat(43);
        let folder = dir.0.join("manual-drafts").join(&id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(MANIFEST);
        let step = |id: &str, process_id| {
            serde_json::json!({
                "id": id, "process_id": process_id, "instruction":"", "notes":"",
                "capture":null,"pairing":"pending"
            })
        };
        let v2 = serde_json::json!({"version":2,"title":"Cover","processes":[
            {"id":8,"title":"First","description":"A"}, {"id":2,"title":"Second","description":"B"}
        ],"steps":[step("step-g4",2),step("step-g9",8),step("step-g12",2)]});
        fs::write(&path, serde_json::to_vec(&v2).unwrap()).unwrap();
        let mut draft = load(&dir.0, &id).unwrap();
        save(&dir.0, &mut draft).unwrap();
        let saved = fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
            v2
        );
        assert_eq!(draft.saved_id(), Some(id.as_str()));
        assert_eq!(draft.last_step_number(), 12);
        assert!(!draft.is_dirty());
        assert!(
            draft
                .append_step_to(999, "g13", "Ignored".into(), None, Pairing::Pending)
                .is_none()
        );
        assert!(!draft.edit_process(999, "Ignored".into(), String::new()));
        assert!(!draft.is_dirty());
        assert_eq!(draft.last_step_number(), 12);
        assert_eq!(draft.steps().len(), 3);
        let mut invalid = gentle_core::manual::export::snapshot(&draft);
        invalid
            .append_step_to(8, "g4", "Duplicate".into(), None, Pairing::Pending)
            .unwrap();
        let err = save(&dir.0, &mut invalid).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            err.to_string(),
            "Invalid draft or draft exceeds storage limits"
        );
        assert!(invalid.is_dirty());
        assert_eq!(invalid.saved_id(), Some(id.as_str()));
        assert_eq!(fs::read(&path).unwrap(), saved);
        assert_eq!(fs::read_dir(folder.parent().unwrap()).unwrap().count(), 1);

        let added = draft.create_process("Third".into(), "C".into()).unwrap();
        assert!(draft.edit_process(8, "Renamed".into(), "New description".into()));
        let last = draft
            .append_step_to(added, "g13", "Finish".into(), None, Pairing::Pending)
            .unwrap();
        let mut snapshot = gentle_core::manual::export::snapshot(&draft);
        save(&dir.0, &mut snapshot).unwrap();
        let reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.title(), "Cover");
        assert_eq!(
            reopened
                .processes()
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [8, 2, added]
        );
        let renamed = reopened.process(8).unwrap();
        assert_eq!(
            (renamed.title.as_str(), renamed.description.as_str()),
            ("Renamed", "New description")
        );
        let steps = |id| {
            reopened
                .steps_in_process(id)
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(steps(2), ["step-g4", "step-g12"]);
        assert_eq!(steps(added), [last.as_str()]);

        for (pointer, invalid) in [
            ("/version", serde_json::json!(4)),
            ("/processes/0/id", serde_json::json!(0)),
            ("/processes/1/id", serde_json::json!(8)),
            ("/steps/0/process_id", serde_json::json!(5)),
            ("/steps/0/id", serde_json::json!("step-g01")),
            ("/steps/0/id", serde_json::json!("step-g9")),
            (
                "/steps",
                serde_json::json!(
                    (1..=1025)
                        .map(|i| step(
                            format!("step-g{i}").as_str(),
                            if i % 2 == 0 { 2 } else { 8 }
                        ))
                        .collect::<Vec<_>>()
                ),
            ),
        ] {
            let mut invalid_doc = v2.clone();
            *invalid_doc.pointer_mut(pointer).unwrap() = invalid;
            let bytes = serde_json::to_vec(&invalid_doc).unwrap();
            fs::write(&path, &bytes).unwrap();
            let err = load(&dir.0, &id).err().unwrap();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{pointer}");
            assert_eq!(err.to_string(), "Invalid manual draft or capture");
            assert!(list(&dir.0).unwrap().is_empty());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn manual_store_lists_newest_first_and_skips_broken_drafts() {
        use std::time::{Duration, UNIX_EPOCH};
        let dir = Temp::new();
        let mut draft = Draft::default();
        for (title, time) in [("Latest", 30), ("Older", 10), ("Broken", 20)] {
            draft.edit_title(title.into());
            if draft.processes().is_empty() {
                draft.create_process(title.into(), String::new()).unwrap();
            }
            save(&dir.0, &mut draft).unwrap();
            let path = dir
                .0
                .join("manual-drafts")
                .join(draft.saved_id().unwrap())
                .join(MANIFEST);
            if title == "Broken" {
                fs::write(&path, b"{").unwrap();
            }
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(time))
                .unwrap();
            draft = Draft::default();
        }
        let drafts = list(&dir.0).unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|item| (
                    item.title.as_str(),
                    item.saved_at.duration_since(UNIX_EPOCH).unwrap().as_secs()
                ))
                .collect::<Vec<_>>(),
            [("Latest", 30), ("Older", 10)]
        );
        assert_eq!(load(&dir.0, &drafts[0].id).unwrap().title(), "Latest");
    }

    #[test]
    fn manual_store_rejects_untrusted_documents() {
        let dir = Temp::new();
        let mut current = Draft::default();
        let process_id = current
            .create_process("Prior process".into(), String::new())
            .unwrap();
        save(&dir.0, &mut current).unwrap();
        let id = current.saved_id().unwrap().to_owned();
        current.edit_title("Unsaved".into());
        let process = current.processes()[0].id;
        assert!(current.edit_process(process, "Prior process".into(), "Keep this".into()));
        let folder = dir.0.join("manual-drafts").join(&id);
        let path = folder.join(MANIFEST);
        let valid = fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&valid).unwrap();
        let name = "capture-".to_string() + &"0".repeat(64) + ".png";
        let step = |file: &str, dims, marks| {
            serde_json::json!({
                "id":"step-g1", "process_id":process_id,
                "instruction":"Next", "notes":"", "pairing":"confirmed",
                "capture":{"file":file, "dimensions":dims, "marks":marks}
            })
        };
        let with_step = |step| {
            let mut json = json.clone();
            json["steps"] = serde_json::json!([step]);
            serde_json::to_vec(&json).unwrap()
        };
        let reject = |current: &mut Draft, bytes| {
            fs::write(&path, bytes).unwrap();
            match load(&dir.0, &id) {
                Ok(loaded) => {
                    *current = loaded;
                    panic!("accepted invalid draft");
                }
                Err(err) => assert_ne!(err.kind(), io::ErrorKind::Unsupported),
            }
            assert_eq!(current.title(), "Unsaved");
            assert_eq!(current.process(process).unwrap().description, "Keep this");
            assert_eq!(current.saved_id(), Some(id.as_str()));
            assert!(current.is_dirty());
            assert!(current.steps().is_empty());
        };
        let empty = serde_json::json!([]);
        for omit in [false, true] {
            let mut verified = step(&name, [1, 1], empty.clone());
            verified["pairing"] = "by_user".into();
            if omit {
                verified.as_object_mut().unwrap().remove("capture");
            } else {
                verified["capture"] = serde_json::Value::Null;
            }
            let bytes = with_step(verified);
            fs::write(&path, &bytes).unwrap();
            let err = load(&dir.0, &id)
                .err()
                .expect("image-less verification was accepted");
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert_eq!(err.to_string(), "Invalid manual draft or capture");
            assert!(list(&dir.0).unwrap().is_empty());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        reject(&mut current, b"{".to_vec());
        let mut oversized = valid;
        oversized.resize(MAX_DOCUMENT + 1, b' ');
        reject(&mut current, oversized);
        reject(
            &mut current,
            br#"{"version":2,"title":"","intro":"","steps":[]}"#.to_vec(),
        );
        reject(
            &mut current,
            br#"{"title":"","intro":"","steps":[]}"#.to_vec(),
        );
        reject(
            &mut current,
            with_step(step("../capture.png", [1, 1], empty.clone())),
        );
        reject(
            &mut current,
            with_step(step("capture.png", [1, 1], empty.clone())),
        );
        reject(&mut current, with_step(step(&name, [1, 1], empty.clone())));
        let mut png = std::io::Cursor::new(Vec::new());
        image::GrayImage::new(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        fs::write(folder.join(&name), &png).unwrap();
        reject(&mut current, with_step(step(&name, [1, 1], empty.clone())));
        let correct_name = capture_filename(&png);
        fs::write(folder.join(&correct_name), &png).unwrap();
        reject(
            &mut current,
            with_step(step(&correct_name, [2, 1], empty.clone())),
        );
        reject(
            &mut current,
            with_step(step(
                &correct_name,
                [1, 1],
                serde_json::json!([
                    {"kind":"rect","x":0.8,"y":0.1,"w":0.3,"h":0.5}
                ]),
            )),
        );
        let truncated = &png[..33];
        let name = capture_filename(truncated);
        fs::write(folder.join(&name), truncated).unwrap();
        reject(&mut current, with_step(step(&name, [1, 1], empty)));
    }

    #[test]
    fn manual_store_refuses_to_publish_user_verification_without_a_capture() {
        use gentle_core::manual::Pairing;

        let dir = Temp::new();
        let mut draft = Draft::default();
        let process = draft
            .create_process("Process".into(), String::new())
            .unwrap();
        save(&dir.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        let path = dir.0.join("manual-drafts").join(&id).join(MANIFEST);
        let original = fs::read(&path).unwrap();
        draft
            .append_step_to(
                process,
                "g1",
                "No image".into(),
                None,
                Pairing::UserConfirmed,
            )
            .unwrap();

        let err = save(&dir.0, &mut draft).expect_err("image-less verification was published");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            err.to_string(),
            "Invalid draft or draft exceeds storage limits"
        );
        assert!(draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id.as_str()));
        assert_eq!(draft.steps()[0].pairing, Pairing::UserConfirmed);
        assert_eq!(draft.last_step_number(), 1);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(load(&dir.0, &id).unwrap().steps().is_empty());
        assert_eq!(list(&dir.0).unwrap().len(), 1);
    }

    #[test]
    fn manual_store_capture_verification_preserves_manifest_size_at_the_cap() {
        use gentle_core::manual::{Capture, Pairing};

        let dir = Temp::new();
        let mut png = io::Cursor::new(Vec::new());
        image::GrayImage::new(1, 1)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let mut draft = Draft::default();
        let step = draft.append_pending_step(
            "g1",
            "Next".into(),
            Some(Capture {
                png: png.into_inner(),
                dimensions: [1, 1],
                crop: None,
                marks: vec![],
            }),
        );
        save(&dir.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        let path = dir.0.join("manual-drafts").join(&id).join(MANIFEST);
        let bytes = fs::metadata(&path).unwrap().len() as usize;
        draft.edit_title("x".repeat(MAX_DOCUMENT - bytes));
        save(&dir.0, &mut draft).unwrap();
        let pending = fs::read(&path).unwrap();
        assert_eq!(pending.len(), MAX_DOCUMENT);

        assert!(draft.confirm_capture(&step));
        save(&dir.0, &mut draft).expect("confirm must fit at the unchanged cap");
        let verified = fs::read(&path).unwrap();
        assert_eq!(verified.len(), pending.len());
        let json: serde_json::Value = serde_json::from_slice(&verified).unwrap();
        assert_eq!(json["steps"][0]["pairing"], "by_user");
        let mut reopened = load(&dir.0, &id).unwrap();
        assert_eq!(reopened.steps()[0].pairing, Pairing::UserConfirmed);
        assert!(reopened.remove_capture_confirmation(&step));
        save(&dir.0, &mut reopened).unwrap();
        assert_eq!(fs::read(&path).unwrap(), pending);
        assert_eq!(
            load(&dir.0, &id).unwrap().steps()[0].pairing,
            Pairing::Pending
        );
    }

    #[gpui::test]
    fn manual_editor_grouped_draft_rebinds_and_saves_process_fields(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::super::{BrowserView, ManualEditor};
        use gpui_kit::{AppContext as _, Modifiers, VisualTestContext};

        let dir = Temp::new();
        let data = dir.0.clone();
        let mut draft = Draft::default();
        draft.create_process("First".into(), "First description".into());
        draft.create_process("Second".into(), "Second description".into());
        save(&data, &mut draft).unwrap();
        let id = draft.saved_id().unwrap().to_owned();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(dir);
        });

        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(data.clone(), window, cx));
            view.update(cx, |view, _| {
                let current = view.manual_draft_mut();
                current.create_process("Previous process".into(), "Previous description".into());
                current.mark_saved(id.clone());
            });
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let click = |cx: &mut VisualTestContext, selector| {
            cx.run_until_parked();
            let at = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        };
        click(cx, "manual-editor-open");
        click(cx, "manual-draft-row-0");
        let browser = browser.unwrap();
        browser.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert_eq!(draft.saved_id(), Some(id.as_str()));
            assert_eq!(draft.processes().len(), 2);
            assert!(!draft.is_dirty());
        });
        let intro_visible = cx.debug_bounds("manual-editor-intro").is_some();
        click(cx, "manual-editor-title");
        cx.simulate_input("Updated cover");
        click(cx, "manual-process-description-1");
        cx.simulate_input(" revised");
        click(cx, "manual-editor-save");
        let reopened = load(&data, &id).unwrap();
        assert_eq!(reopened.title(), "Updated cover");
        assert_eq!(
            reopened
                .processes()
                .iter()
                .map(|process| (process.title.as_str(), process.description.as_str()))
                .collect::<Vec<_>>(),
            [
                ("First", "First description revised"),
                ("Second", "Second description")
            ]
        );
        assert!(!reopened.is_dirty());
        assert!(!intro_visible, "grouped drafts must not offer Introduction");
    }

    #[gpui::test]
    fn manual_editor_saves_zero_and_one_process(cx: &mut gpui_kit::TestAppContext) {
        use super::super::{BrowserView, ManualEditor};
        use gpui_kit::{AppContext as _, Modifiers, VisualTestContext};

        let dir = Temp::new();
        let data = dir.0.clone();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(dir);
        });
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(data.clone(), window, cx));
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let click = |cx: &mut VisualTestContext, selector| {
            cx.run_until_parked();
            let at = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(at, Modifiers::none());
        };
        cx.run_until_parked();
        assert!(cx.debug_bounds("No recorded steps yet.").is_some());
        assert!(cx.debug_bounds("manual-editor-intro").is_none());
        click(cx, "manual-editor-title");
        cx.simulate_input("Cover only");
        click(cx, "manual-editor-save");
        let browser = browser.unwrap();
        let id = browser.read_with(cx, |view, _| {
            assert!(!view.manual_draft().is_dirty());
            view.manual_draft().saved_id().unwrap().to_owned()
        });
        let reopened = load(&data, &id).unwrap();
        assert_eq!(reopened.title(), "Cover only");
        assert!(reopened.processes().is_empty());
        browser.update(cx, |view, cx| {
            view.manual_draft_mut()
                .create_process("First process".into(), String::new());
            cx.notify();
        });
        click(cx, "manual-editor-save");
        assert!(!browser.read_with(cx, |view, _| view.manual_draft().is_dirty()));
        click(cx, "manual-process-description-1");
        cx.simulate_input("Start here");
        assert!(browser.read_with(cx, |view, _| view.manual_draft().is_dirty()));
        click(cx, "manual-editor-save");
        let reopened = load(&data, &id).unwrap();
        assert_eq!(reopened.title(), "Cover only");
        assert_eq!(reopened.processes().len(), 1);
        assert_eq!(reopened.processes()[0].title, "First process");
        assert_eq!(reopened.processes()[0].description, "Start here");
        assert!(!browser.read_with(cx, |view, _| view.manual_draft().is_dirty()));
    }

    #[gpui::test]
    fn manual_editor_reopens_a_saved_draft_and_invalidates_old_pairings(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::super::{BrowserView, ManualEditor};
        use gpui_kit::{AppContext as _, Modifiers, VisualTestContext};

        let dir = Temp::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let mut ids = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            ids = Some(view.update(cx, |view, _| {
                let step =
                    view.append_pending_capture(None, "Previous step".into(), None, "grant", 1);
                save(&dir.0, view.manual_draft_mut()).unwrap();
                (step, view.manual_draft().saved_id().unwrap().to_owned())
            }));
            browser = Some(view.clone());
            let mut editor = ManualEditor::new(&view, window, cx);
            editor.list_drafts(Some(dir.0.clone()), cx);
            editor
        });
        let browser = browser.unwrap();
        let (step, id) = ids.unwrap();
        let click = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let at = cx.debug_bounds("manual-draft-row-0").unwrap().center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        };
        let generation = browser.read_with(cx, |view, _| view.manual_generation());
        click(cx);
        browser.update(cx, |view, _| {
            assert!(!view.manual_draft().is_dirty());
            assert_eq!(view.manual_draft().saved_id(), Some(id.as_str()));
            assert!(view.take_pending_capture(&step, "grant", 1).is_none());
            assert!(!view.finish_manual_step(&step, generation, true));
            let next = view.append_pending_capture(None, "Continued".into(), None, "grant", 1);
            let number = |id: &str| id.strip_prefix("step-g").unwrap().parse::<u64>().unwrap();
            assert!(number(&next) > number(&step));
        });
    }

    #[test]
    fn manual_store_failed_save_leaves_the_draft_unchanged() {
        let dir = Temp::new();
        // A file where the app data directory should be fails even as root.
        let blocked = dir.0.join("not-a-directory");
        fs::write(&blocked, b"keep").unwrap();
        let mut draft = Draft::default();
        draft.edit_title("Unsaved".into());
        draft
            .create_process("Unsaved".into(), "Still here".into())
            .unwrap();
        assert_ne!(
            save(&blocked, &mut draft).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(draft.title(), "Unsaved");
        assert_eq!(draft.processes()[0].description, "Still here");
        assert!(draft.is_dirty());
        assert!(draft.saved_id().is_none());
        assert_eq!(fs::read(&blocked).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }
}
