//! App-owned draft folders. The manifest commits the set of original PNGs.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read as _, Write as _},
    path::Path,
    time::SystemTime,
};

use gentle_core::manual::{Draft, MAX_DOCUMENT};
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};
use sha2::{Digest as _, Sha256};

use super::super::manual::new_grant as random_token;

const MANIFEST: &str = "draft.json";

pub(super) fn save(data: &Path, draft: &mut Draft) -> io::Result<()> {
    let mut images = BTreeMap::new();
    let manifest = draft
        .encode_document(|capture| {
            let name = capture_filename(&capture.png);
            images.insert(name.clone(), capture.png.as_slice());
            name
        })
        .ok_or_else(|| invalid("Invalid draft or draft exceeds storage limits"))?;
    let nonce =
        random_token().ok_or_else(|| io::Error::other("Could not generate a draft token"))?;
    let id = draft.saved_id().unwrap_or(&nonce).to_owned();
    if !valid_id(&id) {
        return Err(invalid("Invalid draft ID"));
    }
    let root = data.join("manual-drafts");
    fs::create_dir_all(&root)?;
    require_directory(&root)?;
    let target = root.join(&id);
    let staged = root.join(format!(".{nonce}.tmp"));
    fs::create_dir(&staged)?;
    let mut added = Vec::new();
    let result = (|| {
        write(&staged.join(MANIFEST), &manifest)?;
        if draft.saved_id().is_none() {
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
    if result.is_err() {
        for path in added {
            let _ = fs::remove_file(path);
        }
    }
    let _ = fs::remove_dir_all(staged);
    result?;
    draft.mark_saved(id);
    Ok(())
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
        if capture_filename(&png) != name {
            return None;
        }
        let decoder = ImageReader::with_format(io::Cursor::new(&png), ImageFormat::Png)
            .into_decoder()
            .ok()?;
        if decoder.dimensions() != (dimensions[0], dimensions[1]) {
            return None;
        }
        DynamicImage::from_decoder(decoder).ok()?;
        Some(png)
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

fn capture_filename(png: &[u8]) -> String {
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
    use std::path::PathBuf;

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
        draft.edit_manual_text("Setup".into(), "Start here".into());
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
        assert_eq!(json["version"], 1);
        assert_eq!(json["title"], "Setup");
        assert_eq!(json["intro"], "Start here");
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
        assert_eq!((draft.title(), draft.intro()), ("Setup", "Start here"));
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
        draft.edit_manual_text("Updated".into(), "Start here".into());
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
    fn manual_store_lists_newest_first_and_skips_broken_drafts() {
        use std::time::{Duration, UNIX_EPOCH};
        let dir = Temp::new();
        let mut draft = Draft::default();
        for (title, time) in [("Latest", 30), ("Older", 10), ("Broken", 20)] {
            draft.edit_manual_text(title.into(), String::new());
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
        save(&dir.0, &mut current).unwrap();
        let id = current.saved_id().unwrap().to_owned();
        current.edit_manual_text("Unsaved".into(), "Keep this".into());
        let folder = dir.0.join("manual-drafts").join(&id);
        let path = folder.join(MANIFEST);
        let valid = fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&valid).unwrap();
        let name = "capture-".to_string() + &"0".repeat(64) + ".png";
        let step = |file: &str, dims, marks| {
            serde_json::json!({
                "id":"step-g1", "instruction":"Next", "notes":"", "pairing":"confirmed",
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
            assert_eq!((current.title(), current.intro()), ("Unsaved", "Keep this"));
            assert_eq!(current.saved_id(), Some(id.as_str()));
            assert!(current.is_dirty());
            assert!(current.steps().is_empty());
        };
        let empty = serde_json::json!([]);
        reject(&mut current, b"{".to_vec());
        let mut oversized = valid;
        oversized.resize(1024 * 1024 + 1, b' ');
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
                let step = view.append_pending_capture("Previous step".into(), None, "grant", 1);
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
            assert!(!view.confirm_manual_step(&step, generation));
            let next = view.append_pending_capture("Continued".into(), None, "grant", 1);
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
        draft.edit_manual_text("Unsaved".into(), "Still here".into());
        assert_ne!(
            save(&blocked, &mut draft).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(draft.title(), "Unsaved");
        assert_eq!(draft.intro(), "Still here");
        assert!(draft.is_dirty());
        assert!(draft.saved_id().is_none());
        assert_eq!(fs::read(&blocked).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }
}
