//! App-owned draft folders. The manifest commits the set of original PNGs.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read as _, Write as _},
    path::Path,
};

use gentle_core::manual::Draft;
use sha2::{Digest as _, Sha256};

use super::super::manual::new_grant as random_token;

const MANIFEST: &str = "draft.json";

pub(super) fn save(data: &Path, draft: &mut Draft) -> io::Result<()> {
    let mut images = BTreeMap::new();
    let manifest = draft
        .encode_document(|capture| {
            let hash: String = Sha256::digest(&capture.png)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let name = format!("capture-{hash}.png");
            images.insert(name.clone(), capture.png.as_slice());
            name
        })
        .ok_or_else(|| invalid("Invalid draft or draft exceeds storage limits"))?;
    let nonce =
        random_token().ok_or_else(|| io::Error::other("Could not generate a draft token"))?;
    let id = draft.saved_id().unwrap_or(&nonce).to_owned();
    if id.len() != 43
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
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

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
mod tests {
    use super::*;
    use gentle_core::manual::Capture;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("manual-store-{}", random_token().unwrap()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn manual_store_saves_original_png_and_updates_one_draft_only_on_save() {
        let dir = Temp::new();
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31,
            0, 3, 3, 2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let mut draft = Draft::default();
        draft.edit_manual_text("Setup".into(), "Start here".into());
        let step = draft.append_step(
            "Click Next".into(),
            Capture {
                png: png.to_vec(),
                dimensions: [1, 1],
                marks: vec![],
            },
        );
        draft.append_pending_step("g1", "Needs review".into(), None);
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
