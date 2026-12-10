//! A connection's uploads (docs/remote-protocol.md, Uploads): a phone's
//! images and files received in chunks, under
//! `<data dir>/remote-uploads/<connection>-<n>/<name>`, never a path the phone
//! chose. A finished upload the desktop decodes as an image is kept in memory
//! (its file removed) and goes with the prompt like the composer's images;
//! anything else stays on disk and the prompt names its path like the
//! composer's files. Uploads no prompt referenced are removed with the
//! connection; referenced files stay for the agent to read and are removed by
//! [`sweep`] once older than [`RETENTION`].

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gentle_core::attachments::AttachedFile;
use gentle_core::remote::protocol::{
    self, ChunkReceived, ErrorCode, UploadKind, UploadStarted, Uploaded,
};
use gentle_core::remote::uploads::{CHUNK_SIZE, MAX_PENDING, RETENTION, sanitize_name};

use crate::features::session::{Attachment, MAX_IMAGE_BYTES};

/// The uploads folder's name in the app's data folder.
pub(super) const FOLDER: &str = "remote-uploads";

/// An error answer: its code and message.
pub(super) type Refusal = (ErrorCode, String);

pub(super) struct Uploads {
    /// `None` without a data folder: nothing can be uploaded.
    folder: Option<PathBuf>,
    /// Unique to the connection: starts every upload's folder name.
    connection: String,
    next: u64,
    pending: HashMap<String, Upload>,
}

struct Upload {
    agent_id: String,
    name: String,
    size: u64,
    received: u64,
    /// The upload's own folder, holding only its file.
    dir: PathBuf,
    state: State,
}

enum State {
    Receiving(File),
    Image(Attachment),
    File(AttachedFile),
}

impl Uploads {
    pub(super) fn new(folder: Option<PathBuf>, connection: String) -> Self {
        Self {
            folder,
            connection,
            next: 0,
            pending: HashMap::new(),
        }
    }

    pub(super) fn begin(
        &mut self,
        agent_id: String,
        name: &str,
        size: u64,
    ) -> Result<UploadStarted, Refusal> {
        if self.pending.len() >= MAX_PENDING {
            return Err((
                ErrorCode::BadRequest,
                format!("At most {MAX_PENDING} uploads may wait for a prompt"),
            ));
        }
        let Some(folder) = &self.folder else {
            return Err((
                ErrorCode::NotReady,
                "This computer has no data folder for uploads".into(),
            ));
        };
        self.next += 1;
        let name = sanitize_name(name);
        let dir = folder.join(format!("{}-{}", self.connection, self.next));
        let file = fs::create_dir_all(folder)
            .and_then(|()| fs::create_dir(&dir))
            .and_then(|()| File::create_new(dir.join(&name)))
            .map_err(|error| {
                let _ = fs::remove_dir_all(&dir);
                not_stored(&error)
            })?;
        let upload_id = format!("u{}", self.next);
        self.pending.insert(
            upload_id.clone(),
            Upload {
                agent_id,
                name,
                size,
                received: 0,
                dir,
                state: State::Receiving(file),
            },
        );
        Ok(UploadStarted {
            upload_id,
            chunk_size: CHUNK_SIZE,
        })
    }

    pub(super) fn chunk(
        &mut self,
        id: &str,
        offset: u64,
        data: &str,
    ) -> Result<ChunkReceived, Refusal> {
        let upload = self.pending.get_mut(id).ok_or_else(|| no_upload(id))?;
        let State::Receiving(file) = &mut upload.state else {
            return Err(bad(format!("Upload {id} is already finished")));
        };
        if offset != upload.received {
            return Err(bad(format!(
                "Upload {id} continues at offset {}",
                upload.received
            )));
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| bad("data must be base64".into()))?;
        if bytes.len() as u64 > CHUNK_SIZE {
            return Err(bad(format!(
                "A chunk carries at most {CHUNK_SIZE} decoded bytes"
            )));
        }
        let received = upload.received + bytes.len() as u64;
        if received > upload.size {
            return Err(bad(format!(
                "The chunk goes past the upload's {} bytes",
                upload.size
            )));
        }
        if let Err(error) = file.write_all(&bytes) {
            self.discard(id);
            return Err(not_stored(&error));
        }
        upload.received = received;
        Ok(ChunkReceived { received })
    }

    pub(super) fn end(&mut self, id: &str) -> Result<Uploaded, Refusal> {
        let upload = self.pending.get_mut(id).ok_or_else(|| no_upload(id))?;
        if !matches!(upload.state, State::Receiving(_)) {
            return Err(bad(format!("Upload {id} is already finished")));
        }
        if upload.received != upload.size {
            return Err(bad(format!(
                "Upload {id} has {} of its {} bytes",
                upload.received, upload.size
            )));
        }
        let path = upload.dir.join(&upload.name);
        let image = if upload.size <= MAX_IMAGE_BYTES {
            match fs::read(&path) {
                Ok(bytes) => Attachment::from_bytes(&upload.name, bytes).ok(),
                Err(error) => {
                    self.discard(id);
                    return Err(not_stored(&error));
                }
            }
        } else {
            None
        };
        let kind = if let Some(image) = image {
            // Closes the file before its folder goes.
            upload.state = State::Image(image);
            let _ = fs::remove_dir_all(&upload.dir);
            UploadKind::Image
        } else {
            upload.state = State::File(AttachedFile {
                name: upload.name.clone(),
                canonical: fs::canonicalize(&path).unwrap_or_else(|_| path.clone()),
                path,
                bytes: upload.size,
            });
            UploadKind::File
        };
        Ok(Uploaded {
            kind,
            name: upload.name.clone(),
            size: upload.size,
        })
    }

    pub(super) fn cancel(&mut self, id: &str) -> Result<(), Refusal> {
        if !self.pending.contains_key(id) {
            return Err(no_upload(id));
        }
        self.discard(id);
        Ok(())
    }

    /// The finished uploads `ids` name for a prompt to `agent_id`: images
    /// and files, each in the order given. They stay pending until [`sent`].
    ///
    /// [`sent`]: Self::sent
    pub(super) fn resolve(
        &self,
        agent_id: &str,
        ids: &[String],
    ) -> Result<(Vec<Attachment>, Vec<AttachedFile>), Refusal> {
        let (mut images, mut files) = (Vec::new(), Vec::new());
        for id in ids {
            let upload = self
                .pending
                .get(id)
                .ok_or_else(|| bad(format!("No upload {id} waiting for a prompt")))?;
            if upload.agent_id != agent_id {
                return Err(bad(format!("Upload {id} is for another agent")));
            }
            match &upload.state {
                State::Receiving(_) => return Err(bad(format!("Upload {id} is not finished"))),
                State::Image(image) => images.push(image.clone()),
                State::File(file) => files.push(file.clone()),
            }
        }
        Ok((images, files))
    }

    /// A prompt carried `ids`: they leave the connection, their files stay
    /// for the agent.
    pub(super) fn sent(&mut self, ids: &[String]) {
        for id in ids {
            self.pending.remove(id);
        }
    }

    fn discard(&mut self, id: &str) {
        if let Some(upload) = self.pending.remove(id) {
            remove(upload);
        }
    }
}

impl Drop for Uploads {
    /// The connection ended: uploads no prompt referenced go.
    fn drop(&mut self) {
        for (_, upload) in self.pending.drain() {
            remove(upload);
        }
    }
}

fn remove(upload: Upload) {
    let Upload { dir, state, .. } = upload;
    // An open file can't be removed on Windows.
    drop(state);
    let _ = fs::remove_dir_all(dir);
}

/// Remove what the uploads `folder` holds that was last changed
/// [`RETENTION`] or more before `now`.
pub(super) fn sweep(folder: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let old = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= RETENTION);
        if !old {
            continue;
        }
        let _ = if metadata.is_dir() {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        };
    }
}

/// The answer to an upload request.
pub(super) fn frame(id: &str, outcome: Result<impl serde::Serialize, Refusal>) -> String {
    match outcome {
        Ok(result) => protocol::result(id, &result),
        Err((code, message)) => protocol::error(Some(id), code, &message, None),
    }
}

fn bad(message: String) -> Refusal {
    (ErrorCode::BadRequest, message)
}

fn no_upload(id: &str) -> Refusal {
    (ErrorCode::NotFound, format!("No upload {id}"))
}

fn not_stored(error: &std::io::Error) -> Refusal {
    (
        ErrorCode::NotReady,
        format!("Could not store the upload: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::FixtureFolder;
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    fn uploads(dir: &Path) -> Uploads {
        Uploads::new(Some(dir.join(FOLDER)), "c1".into())
    }

    fn code<T>(result: Result<T, Refusal>) -> ErrorCode {
        match result {
            Ok(_) => panic!("expected a refusal"),
            Err((code, _)) => code,
        }
    }

    /// Upload `bytes` whole in one chunk, finished.
    fn upload(uploads: &mut Uploads, agent: &str, name: &str, bytes: &[u8]) -> (String, Uploaded) {
        let id = uploads
            .begin(agent.into(), name, bytes.len() as u64)
            .unwrap()
            .upload_id;
        uploads.chunk(&id, 0, &STANDARD.encode(bytes)).unwrap();
        let done = uploads.end(&id).unwrap();
        (id, done)
    }

    fn stored(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir.join(FOLDER))
            .into_iter()
            .flatten()
            .flatten()
        {
            for file in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                found.push(file.path());
            }
        }
        found.sort();
        found
    }

    #[test]
    fn chunks_arrive_in_order_and_a_text_file_stays_on_disk() {
        let dir = FixtureFolder::new("uploads-order");
        let mut uploads = uploads(&dir);
        let started = uploads.begin("a1".into(), "notes.txt", 11).unwrap();
        assert_eq!(
            started,
            UploadStarted {
                upload_id: "u1".into(),
                chunk_size: 512 * 1024
            }
        );
        assert_eq!(
            uploads.chunk("u1", 0, &STANDARD.encode("hello ")),
            Ok(ChunkReceived { received: 6 })
        );
        // A gap, a repeat and a past offset are refused and change nothing.
        for offset in [0, 3, 7] {
            assert_eq!(
                code(uploads.chunk("u1", offset, &STANDARD.encode("world"))),
                ErrorCode::BadRequest
            );
        }
        assert_eq!(
            uploads.chunk("u1", 6, &STANDARD.encode("world")),
            Ok(ChunkReceived { received: 11 })
        );
        assert_eq!(
            uploads.end("u1"),
            Ok(Uploaded {
                kind: UploadKind::File,
                name: "notes.txt".into(),
                size: 11
            })
        );
        let path = dir.join(FOLDER).join("c1-1").join("notes.txt");
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello world");
        let (images, files) = uploads.resolve("a1", &["u1".into()]).unwrap();
        assert!(images.is_empty());
        assert_eq!(files.len(), 1);
        assert_eq!(
            (files[0].name.as_str(), &files[0].path, files[0].bytes),
            ("notes.txt", &path, 11)
        );
        // A finished upload takes no more chunks and ends once.
        assert_eq!(code(uploads.chunk("u1", 11, "")), ErrorCode::BadRequest);
        assert_eq!(code(uploads.end("u1")), ErrorCode::BadRequest);
    }

    #[test]
    fn overflow_bad_data_and_a_short_upload_are_refused() {
        let dir = FixtureFolder::new("uploads-overflow");
        let mut uploads = uploads(&dir);
        let id = uploads.begin("a1".into(), "a.bin", 4).unwrap().upload_id;
        assert_eq!(
            code(uploads.chunk(&id, 0, &STANDARD.encode("12345"))),
            ErrorCode::BadRequest
        );
        assert_eq!(
            code(uploads.chunk(&id, 0, "not base64!")),
            ErrorCode::BadRequest
        );
        let big = vec![0u8; 512 * 1024 + 1];
        let id2 = uploads
            .begin("a1".into(), "big.bin", big.len() as u64)
            .unwrap()
            .upload_id;
        assert_eq!(
            code(uploads.chunk(&id2, 0, &STANDARD.encode(&big))),
            ErrorCode::BadRequest
        );
        assert_eq!(
            uploads.chunk(&id, 0, &STANDARD.encode("123")),
            Ok(ChunkReceived { received: 3 })
        );
        // Ending early says how much arrived; the upload can still finish.
        let (error_code, message) = uploads.end(&id).unwrap_err();
        assert_eq!(
            (error_code, message.as_str()),
            (ErrorCode::BadRequest, "Upload u1 has 3 of its 4 bytes")
        );
        assert_eq!(
            uploads.chunk(&id, 3, &STANDARD.encode("4")),
            Ok(ChunkReceived { received: 4 })
        );
        assert_eq!(uploads.end(&id).unwrap().kind, UploadKind::File);
        assert_eq!(code(uploads.chunk("u9", 0, "")), ErrorCode::NotFound);
        assert_eq!(code(uploads.end("u9")), ErrorCode::NotFound);
        assert_eq!(code(uploads.cancel("u9")), ErrorCode::NotFound);
    }

    #[test]
    fn a_phone_name_never_leaves_the_upload_folder() {
        let dir = FixtureFolder::new("uploads-names");
        let mut uploads = uploads(&dir);
        let (_, done) = upload(&mut uploads, "a1", "../../escape.txt", b"x");
        assert_eq!(done.name, "escape.txt");
        let (_, done) = upload(&mut uploads, "a1", "..", b"y");
        assert_eq!(done.name, "attachment");
        assert_eq!(
            stored(&dir),
            [
                dir.join(FOLDER).join("c1-1").join("escape.txt"),
                dir.join(FOLDER).join("c1-2").join("attachment"),
            ]
        );
        assert!(!dir.join("escape.txt").exists());
    }

    #[test]
    fn at_most_eight_uploads_wait_and_a_cancel_frees_a_place() {
        let dir = FixtureFolder::new("uploads-limit");
        let mut uploads = uploads(&dir);
        for n in 0..8 {
            uploads.begin("a1".into(), &format!("{n}.txt"), 1).unwrap();
        }
        assert_eq!(
            code(uploads.begin("a1".into(), "9.txt", 1)),
            ErrorCode::BadRequest
        );
        assert_eq!(stored(&dir).len(), 8);
        assert_eq!(uploads.cancel("u3"), Ok(()));
        assert_eq!(stored(&dir).len(), 7);
        assert!(!dir.join(FOLDER).join("c1-3").exists());
        assert_eq!(
            uploads.begin("a1".into(), "9.txt", 1).unwrap().upload_id,
            "u9"
        );
    }

    #[test]
    fn an_image_goes_in_memory_and_other_bytes_stay_files() {
        let dir = FixtureFolder::new("uploads-kinds");
        let mut uploads = uploads(&dir);
        let (image, done) = upload(&mut uploads, "a1", "photo.png", PNG);
        assert_eq!(
            (done.kind, done.size),
            (UploadKind::Image, PNG.len() as u64)
        );
        // A file named like an image is judged by its bytes.
        let (file, done) = upload(&mut uploads, "a1", "fake.png", b"not an image");
        assert_eq!(done.kind, UploadKind::File);
        assert_eq!(
            stored(&dir),
            [dir.join(FOLDER).join("c1-2").join("fake.png")]
        );
        let (images, files) = uploads
            .resolve("a1", &[file.clone(), image.clone()])
            .unwrap();
        assert_eq!(
            images,
            [Attachment::from_bytes("photo.png", PNG.to_vec()).unwrap()]
        );
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "fake.png");
    }

    #[test]
    fn a_prompt_resolves_only_finished_uploads_of_its_agent() {
        let dir = FixtureFolder::new("uploads-resolve");
        let mut uploads = uploads(&dir);
        let (done, _) = upload(&mut uploads, "a1", "a.txt", b"a");
        let open = uploads.begin("a1".into(), "b.txt", 1).unwrap().upload_id;
        for (agent, ids) in [
            ("a1", vec![open.clone()]),
            ("a1", vec!["u9".to_owned()]),
            ("a2", vec![done.clone()]),
        ] {
            assert_eq!(code(uploads.resolve(agent, &ids)), ErrorCode::BadRequest);
        }
        assert!(uploads.resolve("a1", std::slice::from_ref(&done)).is_ok());
    }

    #[test]
    fn a_disconnect_removes_only_uploads_no_prompt_referenced() {
        let dir = FixtureFolder::new("uploads-disconnect");
        let mut uploads = uploads(&dir);
        let (sent, _) = upload(&mut uploads, "a1", "sent.txt", b"s");
        upload(&mut uploads, "a1", "kept.txt", b"k");
        uploads.begin("a1".into(), "open.txt", 5).unwrap();
        uploads.sent(std::slice::from_ref(&sent));
        // A referenced upload leaves the pending set.
        assert_eq!(code(uploads.resolve("a1", &[sent])), ErrorCode::BadRequest);
        drop(uploads);
        assert_eq!(
            stored(&dir),
            [dir.join(FOLDER).join("c1-1").join("sent.txt")]
        );
    }

    #[test]
    fn without_a_data_folder_nothing_is_uploaded() {
        let mut uploads = Uploads::new(None, "c1".into());
        assert_eq!(
            code(uploads.begin("a1".into(), "a.txt", 1)),
            ErrorCode::NotReady
        );
    }

    #[test]
    fn the_sweep_removes_what_is_older_than_seven_days() {
        let dir = FixtureFolder::new("uploads-sweep");
        let folder = dir.join(FOLDER);
        fs::create_dir_all(folder.join("c0-1")).unwrap();
        fs::write(folder.join("c0-1").join("old.txt"), "o").unwrap();
        fs::write(folder.join("stray"), "s").unwrap();
        let now = SystemTime::now();
        sweep(&folder, now + Duration::from_secs(6 * 24 * 60 * 60));
        assert!(folder.join("c0-1").join("old.txt").exists());
        assert!(folder.join("stray").exists());
        sweep(&folder, now + RETENTION + Duration::from_secs(60));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        // No folder yet: nothing to do.
        sweep(&dir.join("missing"), now);
    }
}
