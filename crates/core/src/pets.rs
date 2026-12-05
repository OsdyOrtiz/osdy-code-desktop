//! Codex-compatible animated pets: the package format, its validation and
//! which atlas cell to show for an agent state at a given moment.
//!
//! A pet is a folder with a `pet.json` manifest and a spritesheet. Version 2
//! sheets are 8 columns by 11 rows of 192x208 cells (1536x2288); version 1
//! sheets have the first 9 rows only (1536x1872). Rows 0-8 are animation
//! states (row 3, `waving`, is not played); rows 9-10 hold 16 look directions.

use std::collections::BTreeSet;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Deserialize;

use crate::transcript::{Item, ToolStatus};

/// The manifest file inside every pet folder.
pub const MANIFEST_FILE: &str = "pet.json";
/// Width of one atlas cell, in pixels.
pub const CELL_WIDTH: u32 = 192;
/// Height of one atlas cell, in pixels.
pub const CELL_HEIGHT: u32 = 208;
/// Cells per atlas row.
pub const COLUMNS: u32 = 8;
/// How long the failed animation stays after a turn ends in an error.
pub const FAILED_HOLD_MS: u64 = 4_000;
/// Largest manifest accepted, so a stray huge file is never parsed.
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// Longest pet id accepted; it names a folder on import.
const MAX_ID_LEN: usize = 64;

/// The atlas layout a manifest declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteVersion {
    /// Nine animation rows.
    V1,
    /// Nine animation rows plus two look-direction rows.
    V2,
}

impl SpriteVersion {
    /// Rows in the atlas.
    pub fn rows(self) -> u32 {
        match self {
            Self::V1 => 9,
            Self::V2 => 11,
        }
    }

    /// The exact atlas size, in pixels.
    pub fn atlas_size(self) -> (u32, u32) {
        (COLUMNS * CELL_WIDTH, self.rows() * CELL_HEIGHT)
    }
}

/// A validated `pet.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetManifest {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub version: SpriteVersion,
    /// Relative to the pet folder; never leaves it.
    pub spritesheet_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawManifest {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    sprite_version_number: Option<u32>,
    spritesheet_path: String,
}

/// Why a pet can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PetError {
    /// The manifest is missing, unreadable or not the expected JSON.
    Manifest(String),
    /// The id is empty, too long or has characters unfit for a folder name.
    InvalidId(String),
    /// `spriteVersionNumber` is neither 1 nor 2.
    UnsupportedVersion(u32),
    /// `spritesheetPath` is absolute or leaves the pet folder.
    UnsafePath(String),
    /// The spritesheet is missing or can't be read.
    Spritesheet(String),
    /// A stored companion could not be deleted.
    Delete(String),
    /// The package no longer matches the one shown in the deletion dialog.
    ChangedSinceConfirmation,
    /// The spritesheet isn't the size its version requires.
    Dimensions {
        expected: (u32, u32),
        found: (u32, u32),
    },
}

impl std::fmt::Display for PetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Manifest(reason) => write!(f, "invalid pet.json: {reason}"),
            Self::InvalidId(id) => write!(f, "invalid pet id: {id:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported spriteVersionNumber: {v}"),
            Self::UnsafePath(path) => write!(f, "spritesheetPath leaves the pet folder: {path}"),
            Self::Spritesheet(reason) => write!(f, "unreadable spritesheet: {reason}"),
            Self::Delete(reason) => f.write_str(reason),
            Self::ChangedSinceConfirmation => {
                f.write_str("This companion changed since you confirmed; nothing was deleted.")
            }
            Self::Dimensions { expected, found } => write!(
                f,
                "spritesheet is {}x{}, expected {}x{}",
                found.0, found.1, expected.0, expected.1
            ),
        }
    }
}

impl std::error::Error for PetError {}

/// Parses and validates a manifest's text.
pub fn parse_manifest(json: &str) -> Result<PetManifest, PetError> {
    let raw: RawManifest =
        serde_json::from_str(json).map_err(|e| PetError::Manifest(e.to_string()))?;
    let id = raw.id.trim().to_string();
    if !valid_id(&id) {
        return Err(PetError::InvalidId(raw.id));
    }
    // Codex treats a missing version as v1.
    let version = match raw.sprite_version_number.unwrap_or(1) {
        1 => SpriteVersion::V1,
        2 => SpriteVersion::V2,
        other => return Err(PetError::UnsupportedVersion(other)),
    };
    let spritesheet_path = safe_relative_path(&raw.spritesheet_path)
        .ok_or_else(|| PetError::UnsafePath(raw.spritesheet_path.clone()))?;
    let display_name = raw
        .display_name
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| id.clone());
    Ok(PetManifest {
        id,
        display_name,
        description: raw.description.trim().to_string(),
        version,
        spritesheet_path,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw.trim());
    if raw.trim().is_empty() || raw.contains('\\') {
        return None;
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!clean.as_os_str().is_empty()).then_some(clean)
}

/// Checks an atlas size against what the version requires.
pub fn check_dimensions(version: SpriteVersion, width: u32, height: u32) -> Result<(), PetError> {
    let expected = version.atlas_size();
    if (width, height) == expected {
        Ok(())
    } else {
        Err(PetError::Dimensions {
            expected,
            found: (width, height),
        })
    }
}

/// Where a pet was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetSource {
    /// Copied into the app's own data folder.
    Imported,
    /// Included in the binary; never extracted to a store.
    Builtin,
    /// Installed for Codex; read, never written.
    Codex,
}

/// The original files of an included companion.
pub struct EmbeddedPet {
    pub manifest: &'static str,
    pub sprite_path: &'static str,
    pub spritesheet: &'static [u8],
}

impl std::fmt::Debug for EmbeddedPet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbeddedPet")
            .field("sprite_path", &self.sprite_path)
            .finish_non_exhaustive()
    }
}

impl PartialEq for EmbeddedPet {
    fn eq(&self, other: &Self) -> bool {
        // Each compiled-in pair has one static identity. Comparing artwork
        // byte by byte would be unnecessary on every render.
        std::ptr::eq(self, other)
    }
}

impl Eq for EmbeddedPet {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PetLocation {
    Imported(PathBuf),
    Builtin(&'static EmbeddedPet),
    Codex(PathBuf),
}

/// A pet whose manifest and spritesheet passed validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetPackage {
    pub manifest: PetManifest,
    pub location: PetLocation,
}

impl PetPackage {
    pub fn source(&self) -> PetSource {
        match self.location {
            PetLocation::Imported(_) => PetSource::Imported,
            PetLocation::Builtin(_) => PetSource::Builtin,
            PetLocation::Codex(_) => PetSource::Codex,
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        match &self.location {
            PetLocation::Imported(dir) | PetLocation::Codex(dir) => Some(dir),
            PetLocation::Builtin(_) => None,
        }
    }

    /// The spritesheet path, for filesystem packages only.
    pub fn spritesheet(&self) -> Option<PathBuf> {
        self.dir()
            .map(|dir| dir.join(&self.manifest.spritesheet_path))
    }
}

/// Validate the manifest and dimensions directly from the compiled-in pair.
pub fn load_builtin(id: &str, files: &'static EmbeddedPet) -> Result<PetPackage, PetError> {
    if files.manifest.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(PetError::Manifest("included manifest is too large".into()));
    }
    let manifest = parse_manifest(files.manifest)?;
    if manifest.id != id {
        return Err(PetError::Manifest(format!(
            "expected included companion {id}"
        )));
    }
    if manifest.spritesheet_path != Path::new(files.sprite_path) {
        return Err(PetError::UnsafePath(
            manifest.spritesheet_path.display().to_string(),
        ));
    }
    validate_atlas(
        image::ImageReader::new(Cursor::new(files.spritesheet)),
        manifest.version,
    )?;
    Ok(PetPackage {
        manifest,
        location: PetLocation::Builtin(files),
    })
}

fn validate_atlas(
    reader: image::ImageReader<impl io::BufRead + io::Seek>,
    version: SpriteVersion,
) -> Result<(), PetError> {
    let (width, height) = reader
        .with_guessed_format()
        .map_err(|e| PetError::Spritesheet(e.to_string()))?
        .into_dimensions()
        .map_err(|e| PetError::Spritesheet(e.to_string()))?;
    check_dimensions(version, width, height)
}

/// Reads and validates the pet in `dir`: manifest, path and atlas size (read
/// from the image header, without decoding the pixels).
pub fn load_package(dir: &Path, source: PetSource) -> Result<PetPackage, PetError> {
    let location = match source {
        PetSource::Imported => PetLocation::Imported(dir.to_path_buf()),
        PetSource::Codex => PetLocation::Codex(dir.to_path_buf()),
        PetSource::Builtin => {
            return Err(PetError::Manifest(
                "included companions are not folders".into(),
            ));
        }
    };
    let manifest_path = dir.join(MANIFEST_FILE);
    let size = fs::metadata(&manifest_path)
        .map_err(|e| PetError::Manifest(e.to_string()))?
        .len();
    if size > MAX_MANIFEST_BYTES {
        return Err(PetError::Manifest(format!("{size} bytes is too large")));
    }
    let text = fs::read_to_string(&manifest_path).map_err(|e| PetError::Manifest(e.to_string()))?;
    let manifest = parse_manifest(&text)?;
    let sheet = dir.join(&manifest.spritesheet_path);
    // A symlink could point the sheet outside the folder.
    let meta = fs::symlink_metadata(&sheet).map_err(|e| PetError::Spritesheet(e.to_string()))?;
    if !meta.is_file() {
        return Err(PetError::Spritesheet("not a regular file".into()));
    }
    // Nor a symlinked folder on the way.
    let inside = fs::canonicalize(&sheet)
        .and_then(|sheet| Ok(sheet.starts_with(fs::canonicalize(dir)?)))
        .map_err(|e| PetError::Spritesheet(e.to_string()))?;
    if !inside {
        return Err(PetError::UnsafePath(
            manifest.spritesheet_path.display().to_string(),
        ));
    }
    let reader =
        image::ImageReader::open(&sheet).map_err(|e| PetError::Spritesheet(e.to_string()))?;
    validate_atlas(reader, manifest.version)?;
    Ok(PetPackage { manifest, location })
}

/// Every valid pet directly under `root`, sorted by display name. Hidden and
/// invalid folders are skipped; a missing root yields none.
pub fn list_packages(root: &Path, source: PetSource) -> Vec<PetPackage> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut pets: Vec<PetPackage> = entries
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| load_package(&entry.path(), source).ok())
        .collect();
    pets.sort_by(|a, b| {
        a.manifest
            .display_name
            .to_lowercase()
            .cmp(&b.manifest.display_name.to_lowercase())
            .then_with(|| a.manifest.id.cmp(&b.manifest.id))
    });
    pets
}

/// Pets from both places; an imported pet hides a Codex pet with the same id.
pub fn list_all(imported_root: &Path, codex_root: Option<&Path>) -> Vec<PetPackage> {
    merge_packages(
        list_packages(imported_root, PetSource::Imported)
            .into_iter()
            .chain(
                codex_root
                    .into_iter()
                    .flat_map(|dir| list_packages(dir, PetSource::Codex)),
            ),
    )
}

/// Keep the first package for each exact manifest ID, in precedence order.
pub fn merge_packages(packages: impl IntoIterator<Item = PetPackage>) -> Vec<PetPackage> {
    let mut seen = std::collections::HashSet::new();
    packages
        .into_iter()
        .filter(|package| seen.insert(package.manifest.id.clone()))
        .collect()
}

/// The Codex pets folder: `$CODEX_HOME/pets`, else `~/.codex/pets`.
pub fn codex_pets_dir(codex_home: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match codex_home.map(str::trim).filter(|v| !v.is_empty()) {
        Some(codex_home) => Some(Path::new(codex_home).join("pets")),
        None => home.map(|home| home.join(".codex").join("pets")),
    }
}

/// Validates the pet in `source_dir` and copies its manifest and spritesheet
/// into `dest_root/<id>/`. Replacements match existing folder names regardless
/// of ASCII case, without rewriting the manifest or the installed folder name.
/// The application must own `dest_root` and serialize writes to its pet store.
pub fn import_package(source_dir: &Path, dest_root: &Path) -> Result<PetPackage, PetError> {
    let source = load_package(source_dir, PetSource::Imported)?;
    let id = &source.manifest.id;
    fs::create_dir_all(dest_root).map_err(import_io)?;
    let dest = import_destination(dest_root, id)?;

    let staging = ImportDir::create(dest_root, id, "importing").map_err(import_io)?;
    let sheet_dest = staging.path.join(&source.manifest.spritesheet_path);
    if let Some(parent) = sheet_dest.parent() {
        fs::create_dir_all(parent).map_err(import_io)?;
    }
    copy_for_import(
        &source_dir.join(MANIFEST_FILE),
        &staging.path.join(MANIFEST_FILE),
    )
    .and_then(|()| {
        copy_for_import(
            &source_dir.join(&source.manifest.spritesheet_path),
            &sheet_dest,
        )
    })
    .map_err(import_io)?;
    let mut package = load_package(&staging.path, PetSource::Imported)?;
    if package.manifest != source.manifest {
        return Err(PetError::Manifest("manifest changed during import".into()));
    }

    if imported_directory_exists(&dest)? {
        let mut backup = ImportDir::create(dest_root, id, "backup").map_err(import_io)?;
        // Reserve a unique directory and rename into an unused path inside it
        // (Windows cannot rename a directory over an existing directory).
        let previous = backup.path.join("previous");
        fs::rename(&dest, &previous).map_err(import_io)?;
        if let Err(error) = fs::rename(&staging.path, &dest) {
            if let Err(restore) = fs::rename(&previous, &dest) {
                backup.cleanup = false;
                return Err(PetError::Spritesheet(format!(
                    "replacement failed: {error}; could not restore {}: {restore}",
                    previous.display()
                )));
            }
            return Err(import_io(error));
        }
        // Commit succeeded; the guard removes the old copy if possible.
    } else {
        fs::rename(&staging.path, &dest).map_err(import_io)?;
    }
    package.location = PetLocation::Imported(dest);
    Ok(package)
}

/// The identity of the stored companion when deletion is proposed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteIdentity {
    id: String,
    dir: PathBuf,
    manifest_hash: u64,
    sprite_hash: u64,
}

impl DeleteIdentity {
    /// Read the selected package's identity before showing the dialog.
    /// The caller owns the store and serializes changes to it, as in deletion.
    pub fn capture(package: &PetPackage) -> Result<Self, PetError> {
        let PetLocation::Imported(dir) = &package.location else {
            return Err(PetError::Delete("not an imported companion".into()));
        };
        let root = dir
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let root: PathBuf = root.components().collect();
        delete_directory(&root)?;
        let dir = checked_package_dir(dir, &fs::canonicalize(root).map_err(delete_io)?)?;
        let (identity, manifest) = Self::read(dir)?;
        if manifest != package.manifest {
            return Err(PetError::ChangedSinceConfirmation);
        }
        Ok(identity)
    }

    fn read(dir: PathBuf) -> Result<(Self, PetManifest), PetError> {
        let mut bytes = Vec::new();
        open_delete_identity_file(&dir, Path::new(MANIFEST_FILE))?
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(delete_io)?;
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(PetError::Manifest("pet.json is too large".into()));
        }
        let text = std::str::from_utf8(&bytes).map_err(|e| PetError::Manifest(e.to_string()))?;
        let manifest = parse_manifest(text)?;
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let sprite_hash =
            sprite_fingerprint(open_delete_identity_file(&dir, &manifest.spritesheet_path)?)?;
        Ok((
            Self {
                id: manifest.id.clone(),
                dir,
                manifest_hash: hasher.finish(),
                sprite_hash,
            },
            manifest,
        ))
    }
}

fn sprite_fingerprint(mut file: fs::File) -> Result<u64, PetError> {
    let len = file.metadata().map_err(delete_io)?.len();
    // Stream only the length observed on open. Folder imports are not
    // limited by the shareable ZIP size, and the buffer stays fixed.
    let mut remaining = len;
    let mut hasher = DefaultHasher::new();
    len.hash(&mut hasher);
    let mut buffer = [0; 8192];
    while remaining > 0 {
        let chunk = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..chunk]).map_err(delete_io)?;
        hasher.write(&buffer[..chunk]);
        remaining -= chunk as u64;
    }
    if file.take(1).read(&mut buffer[..1]).map_err(delete_io)? != 0 {
        return Err(PetError::ChangedSinceConfirmation);
    }
    Ok(hasher.finish())
}

/// Removes the confirmed direct child of the application's private pet store.
/// The caller must own the store, serialize changes to it, and reject Codex
/// overlap in `check_store`, which receives the exact canonical root used here.
pub fn delete_package(
    dest_root: &Path,
    expected: &DeleteIdentity,
    check_store: impl FnOnce(&Path) -> Result<(), PetError>,
) -> Result<(), PetError> {
    let id = &expected.id;
    if !valid_id(id) {
        return Err(PetError::InvalidId(id.clone()));
    }
    // Reject a linked store entry even with a trailing `/.`, but allow aliases
    // in its ancestors. From here on, use only the resolved store path.
    let dest_root: PathBuf = dest_root.components().collect();
    delete_directory(&dest_root)?;
    let root = fs::canonicalize(&dest_root).map_err(delete_io)?;
    check_store(&root)?;
    check_delete_entry(&root, &delete_directory(&root)?)?;
    // Require an actual directory entry, not a constructed path that the OS
    // could resolve as another name (e.g. a trailing dot on Windows).
    let Some(dest) = installed_destination(&root, id).map_err(delete_io)? else {
        return Err(PetError::ChangedSinceConfirmation);
    };
    let canonical_dest = checked_package_dir(&dest, &root)?;
    if canonical_dest != expected.dir {
        return Err(PetError::ChangedSinceConfirmation);
    }
    check_delete_tree(&dest)?;
    if !DeleteIdentity::read(canonical_dest).is_ok_and(|(actual, _)| actual == *expected) {
        return Err(PetError::ChangedSinceConfirmation);
    }
    load_package(&dest, PetSource::Imported)
        .map_err(|error| PetError::Delete(error.to_string()))?;

    // Use an empty, unique private container. Its child must not exist for
    // rename on Windows. Never run the import guard's best-effort cleanup:
    // a failed deletion must report exactly where the remaining files are.
    let mut trash = ImportDir::create(&root, id, "trash").map_err(delete_io)?;
    trash.cleanup = false;
    let removed = trash.path.join("package");
    if let Err(error) = fs::rename(&dest, &removed) {
        return match fs::remove_dir(&trash.path) {
            Ok(()) => Err(delete_io(error)),
            Err(cleanup) => Err(delete_leftover(&trash.path, cleanup)),
        };
    }
    check_delete_tree(&removed).map_err(|error| delete_leftover(&trash.path, error))?;
    fs::remove_dir_all(&removed)
        .and_then(|()| fs::remove_dir(&trash.path))
        .map_err(|error| delete_leftover(&trash.path, error))
}

fn delete_io(error: io::Error) -> PetError {
    PetError::Delete(error.to_string())
}

fn delete_leftover(path: &Path, error: impl std::fmt::Display) -> PetError {
    PetError::Delete(format!("could not clean up {}: {error}", path.display()))
}

fn delete_directory(path: &Path) -> Result<fs::Metadata, PetError> {
    let metadata = fs::symlink_metadata(path).map_err(delete_io)?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err(PetError::Delete(format!(
            "not a regular folder: {}",
            path.display()
        )));
    }
    Ok(metadata)
}

fn checked_package_dir(path: &Path, root: &Path) -> Result<PathBuf, PetError> {
    delete_directory(path)?;
    let dir = fs::canonicalize(path).map_err(delete_io)?;
    if dir.parent() != Some(root) {
        return Err(PetError::Delete(format!(
            "folder is outside the pet store: {}",
            path.display()
        )));
    }
    check_delete_entry(&dir, &delete_directory(&dir)?)?;
    Ok(dir)
}

// Only walk direct children of the checked package directory. Older folder
// imports may store their sheet in a subfolder, so validate each hop before
// descending, not just the final file.
fn open_delete_identity_file(dir: &Path, relative: &Path) -> Result<fs::File, PetError> {
    let unsafe_path = || PetError::UnsafePath(relative.display().to_string());
    let mut parent = dir.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return Err(unsafe_path());
        };
        #[cfg(windows)]
        if part.to_string_lossy().contains(':') {
            return Err(unsafe_path());
        }
        let path = parent.join(part);
        let meta = fs::symlink_metadata(&path).map_err(delete_io)?;
        check_delete_entry(&path, &meta)?;
        let canonical = fs::canonicalize(&path).map_err(delete_io)?;
        if canonical.parent() != Some(parent.as_path()) {
            return Err(unsafe_path());
        }
        if parts.peek().is_some() {
            delete_directory(&canonical)?;
            parent = canonical;
            continue;
        }
        if !meta.is_file() {
            return Err(PetError::Delete(format!(
                "{} is not a regular file",
                relative.display()
            )));
        }
        let file = fs::File::open(canonical).map_err(delete_io)?;
        // On Linux a bind mount over a file can also share the parent's dev.
        #[cfg(target_os = "linux")]
        if file_mount_id(&file, &path)? != mount_id(&parent)? {
            return Err(unsafe_path());
        }
        return Ok(file);
    }
    Err(unsafe_path())
}

fn check_delete_tree(dir: &Path) -> Result<(), PetError> {
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path).map_err(delete_io)?;
        check_delete_entry(&path, &metadata)?;
        if metadata.is_dir() {
            for entry in fs::read_dir(path).map_err(delete_io)? {
                pending.push(entry.map_err(delete_io)?.path());
            }
        }
    }
    Ok(())
}

fn check_delete_entry(path: &Path, metadata: &fs::Metadata) -> Result<(), PetError> {
    let error = || {
        PetError::Delete(format!(
            "linked or special entry in the pet store: {}",
            path.display()
        ))
    };
    if is_link(metadata) || !(metadata.is_dir() || metadata.is_file()) {
        return Err(error());
    }
    // Never recurse into a mounted directory. Linux bind mounts can share
    // the parent's device number, so also compare the kernel's mount IDs.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let parent = path.parent().ok_or_else(error)?;
        if metadata.dev() != fs::symlink_metadata(parent).map_err(delete_io)?.dev() {
            return Err(error());
        }
        #[cfg(target_os = "linux")]
        if metadata.is_dir() && mount_id(path)? != mount_id(parent)? {
            return Err(error());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn mount_id(path: &Path) -> Result<u64, PetError> {
    file_mount_id(&fs::File::open(path).map_err(delete_io)?, path)
}

#[cfg(target_os = "linux")]
fn file_mount_id(file: &fs::File, path: &Path) -> Result<u64, PetError> {
    use std::os::fd::AsRawFd;
    let info =
        fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd())).map_err(delete_io)?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))
        .and_then(|value| value.trim().parse().ok())
        .ok_or_else(|| {
            PetError::Delete(format!("could not verify the mount of {}", path.display()))
        })
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x0400 != 0 {
            return true; // Includes junctions and volume mount points.
        }
    }
    metadata.is_symlink()
}

fn import_io(error: io::Error) -> PetError {
    PetError::Spritesheet(error.to_string())
}

fn copy_for_import(source: &Path, dest: &Path) -> io::Result<()> {
    // Copy bytes only: do not inherit source permissions such as read-only.
    io::copy(
        &mut fs::File::open(source)?,
        &mut fs::File::create_new(dest)?,
    )?;
    Ok(())
}

fn import_destination(root: &Path, id: &str) -> Result<PathBuf, PetError> {
    Ok(installed_destination(root, id)
        .map_err(import_io)?
        .unwrap_or_else(|| root.join(id)))
}

fn installed_destination(root: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    let mut matching = None;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(id))
            && matching.replace(entry.path()).is_some()
        {
            return Err(io::Error::other(format!(
                "multiple installed folders match pet id {id:?}"
            )));
        }
    }
    Ok(matching)
}

fn imported_directory_exists(path: &Path) -> Result<bool, PetError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(import_io(error)),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x0400 != 0 {
            return Err(PetError::Spritesheet(
                "destination is a symbolic link or junction".into(),
            ));
        }
    }
    if !metadata.is_dir() || metadata.is_symlink() {
        return Err(PetError::Spritesheet(
            "destination is not a regular folder".into(),
        ));
    }
    Ok(true)
}

struct ImportDir {
    path: PathBuf,
    cleanup: bool,
}

impl ImportDir {
    fn create(root: &Path, id: &str, suffix: &str) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..16 {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!(".{id}-{}-{seq}.{suffix}", std::process::id()));
            match builder.create(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        cleanup: true,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve a temporary pet folder",
        ))
    }
}

impl Drop for ImportDir {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// The animation a pet plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetState {
    Idle,
    RunningRight,
    RunningLeft,
    /// Codex's `jumping` row: subagents or background jobs are running.
    Jumping,
    Running,
    Waiting,
    Failed,
    Review,
}

impl PetState {
    /// The atlas row of this animation.
    pub fn row(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::RunningRight => 1,
            Self::RunningLeft => 2,
            Self::Jumping => 4,
            Self::Failed => 5,
            Self::Waiting => 6,
            Self::Running => 7,
            Self::Review => 8,
        }
    }

    /// How long each frame shows, in milliseconds; one entry per column.
    pub fn durations(self) -> &'static [u64] {
        match self {
            Self::Idle => &[280, 110, 110, 140, 140, 320],
            Self::RunningRight | Self::RunningLeft => &[120, 120, 120, 120, 120, 120, 120, 220],
            Self::Running => &[120, 120, 120, 120, 120, 220],
            Self::Jumping => &[140, 140, 140, 140, 280],
            Self::Waiting => &[150, 150, 150, 150, 150, 260],
            Self::Failed => &[140, 140, 140, 140, 140, 140, 140, 240],
            Self::Review => &[150, 150, 150, 150, 150, 280],
        }
    }
}

/// Select the drag animation by pointer direction, keeping the last pose on
/// moves with no horizontal component.
pub fn drag_state(dx: f32, previous: PetState) -> PetState {
    if dx > 0. {
        PetState::RunningRight
    } else if dx < 0. {
        PetState::RunningLeft
    } else {
        previous
    }
}

/// What an agent (or every agent, [`AgentSignals::merge`]) is doing, as the
/// pet needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentSignals {
    /// A turn is in progress.
    pub running: bool,
    /// A question, dialog or approval waits for the person.
    pub awaiting_user: bool,
    /// A review is in progress.
    pub reviewing: bool,
    /// Subagents or background jobs are running.
    pub background: bool,
    /// Milliseconds since the last turn ended in an error, if it did.
    pub failed_ago_ms: Option<u64>,
}

impl AgentSignals {
    /// Several agents as one: a flag set in any of them holds, and the most
    /// recent failure counts. No agents is an idle pet.
    pub fn merge(signals: impl IntoIterator<Item = Self>) -> Self {
        signals.into_iter().fold(Self::default(), |all, one| Self {
            running: all.running || one.running,
            awaiting_user: all.awaiting_user || one.awaiting_user,
            reviewing: all.reviewing || one.reviewing,
            background: all.background || one.background,
            failed_ago_ms: match (all.failed_ago_ms, one.failed_ago_ms) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        })
    }
}

/// The animation for the agent's situation. Asking the person wins over
/// everything, a review over plain work, plain work over subagents and
/// background jobs, and a recent failure shows only while nothing else is
/// going on.
pub fn state_for(signals: AgentSignals) -> PetState {
    if signals.awaiting_user {
        PetState::Waiting
    } else if signals.reviewing {
        PetState::Review
    } else if signals.running {
        PetState::Running
    } else if signals.background {
        PetState::Jumping
    } else if signals
        .failed_ago_ms
        .is_some_and(|ago| ago < FAILED_HOLD_MS)
    {
        PetState::Failed
    } else {
        PetState::Idle
    }
}

/// Whether a review is going on in the conversation: a `gentle_review` call or
/// a `gentle_ui` review surface still running.
pub fn reviewing(items: &[Item]) -> bool {
    items.iter().rev().any(|item| match item {
        Item::Tool {
            name,
            args,
            status: ToolStatus::Running,
            ..
        } => name == "gentle_review" || (name == crate::genui::TOOL && args["kind"] == "review"),
        _ => false,
    })
}

/// Whether the last turn ended in a provider or agent error. A stop the person
/// asked for is not a failure, nor a tool that failed along the way.
pub fn last_turn_failed(items: &[Item]) -> bool {
    for item in items.iter().rev() {
        match item {
            Item::Assistant { error, .. } => {
                return error.as_deref().is_some_and(|e| e != "Aborted");
            }
            Item::User { .. } => return false,
            _ => {}
        }
    }
    false
}

/// How big the pet shows, as a percentage of its 192x208 cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PetSize(u8);

impl Default for PetSize {
    fn default() -> Self {
        Self::MEDIUM
    }
}

impl PetSize {
    pub const MIN_PERCENT: u8 = 25;
    pub const MAX_PERCENT: u8 = 150;
    pub const SMALL: Self = Self(40);
    pub const MEDIUM: Self = Self(55);
    pub const LARGE: Self = Self(75);
    pub const ALL: [Self; 3] = [Self::SMALL, Self::MEDIUM, Self::LARGE];

    pub fn from_percent(percent: f64) -> Self {
        if !percent.is_finite() {
            return Self::default();
        }
        Self(
            percent
                .round()
                .clamp(Self::MIN_PERCENT.into(), Self::MAX_PERCENT.into()) as u8,
        )
    }

    pub fn percent(self) -> u8 {
        self.0
    }

    pub fn scale(self) -> f32 {
        f32::from(self.percent()) / 100.
    }

    fn to_json(self) -> serde_json::Value {
        match self {
            Self::SMALL => "small".into(),
            Self::MEDIUM => "medium".into(),
            Self::LARGE => "large".into(),
            _ => self.percent().into(),
        }
    }
}

/// Where the pet is shown on platforms that support desktop placement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Window,
    Desktop,
}

/// The pet's settings, saved under `pets` in the app's `settings.json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Show a pet at all. Off until the person turns it on.
    pub enabled: bool,
    /// The chosen pet's ID; without a match, only external pets are eligible.
    pub pet: Option<String>,
    /// Hidden binary companions by exact manifest ID; never filters other sources.
    pub hidden_builtins: BTreeSet<String>,
    pub size: PetSize,
    pub messages: crate::pet_voice::MessageLevel,
    pub sound: crate::pet_voice::SoundSettings,
    /// Right and bottom offsets in logical pixels; none uses the default corner.
    pub position: Option<(f32, f32)>,
    pub place: Place,
    /// The desktop window's top-left in native virtual-screen coordinates.
    pub desktop_position: Option<(f32, f32)>,
}

impl Settings {
    pub fn from_json(value: &serde_json::Value) -> Self {
        let size = match value["size"].as_str() {
            Some("small") => PetSize::SMALL,
            Some("large") => PetSize::LARGE,
            _ => value["size"]
                .as_f64()
                .map(PetSize::from_percent)
                .unwrap_or_default(),
        };
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            pet: value["pet"]
                .as_str()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_string),
            hidden_builtins: value["hiddenBuiltins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .filter(|id| valid_id(id))
                .map(str::to_string)
                .collect(),
            size,
            messages: crate::pet_voice::MessageLevel::from_json(&value["messages"]),
            sound: crate::pet_voice::SoundSettings::from_json(&value["sound"]),
            place: match value["place"].as_str() {
                Some("desktop") => Place::Desktop,
                _ => Place::Window,
            },
            desktop_position: (|| {
                let x = value["desktopPosition"]["x"].as_f64()? as f32;
                let y = value["desktopPosition"]["y"].as_f64()? as f32;
                (x.is_finite() && y.is_finite()).then_some((x, y))
            })(),
            position: (|| {
                let right = value["position"]["right"].as_f64()? as f32;
                let bottom = value["position"]["bottom"].as_f64()? as f32;
                (right.is_finite() && bottom.is_finite()).then_some((right, bottom))
            })(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "enabled": self.enabled,
            "pet": self.pet,
            "size": self.size.to_json(),
            "messages": self.messages.to_json(),
            "sound": self.sound.to_json(),
        });
        if !self.hidden_builtins.is_empty() {
            value["hiddenBuiltins"] = serde_json::json!(self.hidden_builtins);
        }
        if let Some((right, bottom)) = self.position {
            value["position"] = serde_json::json!({"right": right, "bottom": bottom});
        }
        if self.place == Place::Desktop {
            value["place"] = "desktop".into();
        }
        if let Some((x, y)) = self.desktop_position {
            value["desktopPosition"] = serde_json::json!({"x": x, "y": y});
        }
        value
    }

    /// The chosen pet, or the first imported or Codex pet if no ID matches.
    pub fn pick<'a>(&self, pets: &'a [PetPackage]) -> Option<&'a PetPackage> {
        self.pet
            .as_deref()
            .and_then(|id| pets.iter().find(|p| p.manifest.id == id))
            .or_else(|| Self::fallback(pets))
    }

    /// Included pets require an explicit choice, even after a deletion.
    pub fn fallback(pets: &[PetPackage]) -> Option<&PetPackage> {
        pets.iter().find(|pet| pet.source() != PetSource::Builtin)
    }
}

/// Clamp a bottom-right offset to the space left by the pet on each axis.
pub fn clamp_offset(
    (right, bottom): (f32, f32),
    (width, height): (f32, f32),
    (window_width, window_height): (f32, f32),
) -> (f32, f32) {
    (
        right.clamp(0., (window_width - width).max(0.)),
        bottom.clamp(0., (window_height - height).max(0.)),
    )
}

/// The sprite's logical extent before any viewport fitting.
pub fn sprite_size(scale: f32) -> (f32, f32) {
    (CELL_WIDTH as f32 * scale, CELL_HEIGHT as f32 * scale)
}

/// Whether the desktop popup needs to apply its configured logical size.
/// Native screen extents are in points on macOS and device pixels on Windows.
pub fn desktop_size_update(
    current: (f32, f32),
    (width, height): (f32, f32),
    screen_scale: f32,
) -> Option<(f32, f32)> {
    let target = (width * screen_scale, height * screen_scale);
    // Native APIs may quantize the window extent; don't resize over sub-unit rounding.
    ((current.0 - target.0).abs() >= 1. || (current.1 - target.1).abs() >= 1.).then_some(target)
}

/// Whether to resynchronize the desktop popup's GPUI scene and native drawable.
pub fn desktop_backing_needs_refresh(
    previous: Option<f32>,
    screen: f32,
    scene: f32,
    layer: Option<f32>,
) -> bool {
    screen.is_finite()
        && screen > 0.
        && (previous != Some(screen)
            || scene != screen
            || layer.is_some_and(|scale| scale != screen))
}

/// A display's usable desktop area and how many screen units fit in a logical pixel.
#[derive(Clone, Copy, Debug)]
pub struct DesktopArea {
    pub origin: (f32, f32),
    pub size: (f32, f32),
    pub scale: f32,
}

/// Place the window at the nearest origin that fits on a display. Areas are
/// ordered primary first; without a saved position use its bottom-right.
/// If the window is larger than a display, anchor it to that edge instead.
pub fn desktop_origin(
    saved: Option<(f32, f32)>,
    (width, height): (f32, f32),
    areas: &[DesktopArea],
) -> Option<(f32, f32)> {
    let fit = |area: &DesktopArea, saved: Option<(f32, f32)>| {
        let (x, y) = area.origin;
        let max_x = x + (area.size.0 - width * area.scale).max(0.);
        let max_y = y + (area.size.1 - height * area.scale).max(0.);
        match saved {
            Some((left, top)) => (left.clamp(x, max_x), top.clamp(y, max_y)),
            None => (max_x, max_y),
        }
    };
    let Some((x, y)) = saved.filter(|(x, y)| x.is_finite() && y.is_finite()) else {
        return areas.first().map(|area| fit(area, None));
    };
    areas
        .iter()
        .map(|area| fit(area, Some((x, y))))
        .min_by(|a, b| {
            let distance = |(left, top): (f32, f32)| (left - x).hypot(top - y);
            distance(*a).total_cmp(&distance(*b))
        })
}

/// One atlas cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub column: u32,
    pub row: u32,
}

impl Cell {
    /// The cell's pixel rectangle in the atlas: x, y, width, height.
    pub fn rect(self) -> (u32, u32, u32, u32) {
        (
            self.column * CELL_WIDTH,
            self.row * CELL_HEIGHT,
            CELL_WIDTH,
            CELL_HEIGHT,
        )
    }
}

/// The nearest v2 look direction for a screen-space offset from the pet's
/// center, clockwise from up. Inside the deadzone, use normal idle instead.
pub fn look_cell(dx: f32, dy: f32, deadzone: f32) -> Option<Cell> {
    if dx.hypot(dy) <= deadzone {
        return None;
    }
    let steps = dx.atan2(-dy).to_degrees() / 22.5;
    // Round exact half-steps toward up, including both edges of sector 000.
    let nearest = (steps.abs() - 0.5).ceil().copysign(steps) as i32;
    let sector = nearest.rem_euclid((2 * COLUMNS) as i32) as u32;
    Some(Cell {
        column: sector % COLUMNS,
        row: SpriteVersion::V1.rows() + sector / COLUMNS,
    })
}

/// The cell to show `elapsed_ms` into a looping animation, and how long until
/// the next one. Reduced motion holds the first idle frame and never advances.
pub fn frame_at(state: PetState, elapsed_ms: u64, reduced_motion: bool) -> (Cell, Option<u64>) {
    if reduced_motion {
        return (
            Cell {
                column: 0,
                row: PetState::Idle.row(),
            },
            None,
        );
    }
    let durations = state.durations();
    let total: u64 = durations.iter().sum();
    let mut t = elapsed_ms % total;
    for (column, &duration) in durations.iter().enumerate() {
        if t < duration {
            return (
                Cell {
                    column: column as u32,
                    row: state.row(),
                },
                Some(duration - t),
            );
        }
        t -= duration;
    }
    unreachable!("t is below the loop's total")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISHA: &str = r#"{
      "id": "lisha",
      "displayName": "Lisha",
      "description": "A warm pixel-art companion.",
      "spriteVersionNumber": 2,
      "spritesheetPath": "spritesheet.webp"
    }"#;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gentle-pets-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_pet(dir: &Path, manifest: &str, sheet: &str, size: (u32, u32)) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
        image::RgbaImage::new(size.0, size.1)
            .save_with_format(dir.join(sheet), image::ImageFormat::Png)
            .unwrap();
    }

    fn manifest(id: &str, version: u32) -> String {
        format!(
            r#"{{"id":"{id}","displayName":"{id}","description":"","spriteVersionNumber":{version},"spritesheetPath":"sheet.png"}}"#
        )
    }

    #[test]
    fn parses_a_codex_v2_manifest() {
        let m = parse_manifest(LISHA).unwrap();
        assert_eq!(m.id, "lisha");
        assert_eq!(m.display_name, "Lisha");
        assert_eq!(m.description, "A warm pixel-art companion.");
        assert_eq!(m.version, SpriteVersion::V2);
        assert_eq!(m.spritesheet_path, PathBuf::from("spritesheet.webp"));
        assert_eq!(m.version.atlas_size(), (1536, 2288));
    }

    #[test]
    fn a_missing_version_means_v1_and_a_missing_name_uses_the_id() {
        let m = parse_manifest(r#"{"id":"cat","spritesheetPath":"s.webp"}"#).unwrap();
        assert_eq!(m.version, SpriteVersion::V1);
        assert_eq!(m.version.atlas_size(), (1536, 1872));
        assert_eq!(m.display_name, "cat");
    }

    #[test]
    fn rejects_bad_manifests() {
        assert!(matches!(parse_manifest("{"), Err(PetError::Manifest(_))));
        assert!(matches!(
            parse_manifest(r#"{"id":"a"}"#),
            Err(PetError::Manifest(_))
        ));
        assert_eq!(
            parse_manifest(r#"{"id":"a","spriteVersionNumber":3,"spritesheetPath":"s"}"#),
            Err(PetError::UnsupportedVersion(3))
        );
        for id in ["", "../up", "a/b", ".hidden", "has space"] {
            let json = format!(r#"{{"id":"{id}","spritesheetPath":"s"}}"#);
            assert!(
                matches!(parse_manifest(&json), Err(PetError::InvalidId(_))),
                "{id}"
            );
        }
    }

    #[test]
    fn the_spritesheet_path_never_leaves_the_folder() {
        for path in ["../s.webp", "/etc/s.webp", "a/../../s.webp", "", "a\\..\\s"] {
            let json = format!(
                r#"{{"id":"a","spritesheetPath":"{}"}}"#,
                path.replace('\\', "\\\\")
            );
            assert!(
                matches!(parse_manifest(&json), Err(PetError::UnsafePath(_))),
                "{path}"
            );
        }
        let m = parse_manifest(r#"{"id":"a","spritesheetPath":"./art/s.webp"}"#).unwrap();
        assert_eq!(m.spritesheet_path, PathBuf::from("art/s.webp"));
    }

    #[test]
    fn checks_atlas_dimensions_per_version() {
        assert_eq!(check_dimensions(SpriteVersion::V2, 1536, 2288), Ok(()));
        assert_eq!(check_dimensions(SpriteVersion::V1, 1536, 1872), Ok(()));
        assert_eq!(
            check_dimensions(SpriteVersion::V1, 1536, 2288),
            Err(PetError::Dimensions {
                expected: (1536, 1872),
                found: (1536, 2288)
            })
        );
    }

    #[test]
    fn lists_valid_pets_and_skips_broken_ones() {
        let root = scratch("list");
        write_pet(
            &root.join("b"),
            &manifest("bee", 2),
            "sheet.png",
            (1536, 2288),
        );
        write_pet(
            &root.join("a"),
            &manifest("ant", 1),
            "sheet.png",
            (1536, 1872),
        );
        write_pet(
            &root.join("wrong"),
            &manifest("wrong", 2),
            "sheet.png",
            (10, 10),
        );
        fs::create_dir_all(root.join("empty")).unwrap();
        let ids: Vec<_> = list_packages(&root, PetSource::Codex)
            .into_iter()
            .map(|p| p.manifest.id)
            .collect();
        assert_eq!(ids, ["ant", "bee"]);
        assert!(list_packages(&root.join("missing"), PetSource::Codex).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lists_only_non_hidden_pets() {
        let root = scratch("hidden");
        for folder in ["moth", ".moth-1.importing", ".moth-1.backup"] {
            write_pet(
                &root.join(folder),
                &manifest("moth", 1),
                "sheet.png",
                (1536, 1872),
            );
        }
        let found = [PetSource::Imported, PetSource::Codex].map(|source| {
            list_packages(&root, source)
                .into_iter()
                .map(|package| package.dir().unwrap().to_path_buf())
                .collect::<Vec<_>>()
        });
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [vec![root.join("moth")], vec![root.join("moth")]]);
    }

    #[test]
    fn imported_pets_hide_codex_pets_with_the_same_id() {
        let root = scratch("all");
        write_pet(
            &root.join("mine/bee"),
            &manifest("bee", 2),
            "sheet.png",
            (1536, 2288),
        );
        write_pet(
            &root.join("codex/bee"),
            &manifest("bee", 2),
            "sheet.png",
            (1536, 2288),
        );
        write_pet(
            &root.join("codex/cat"),
            &manifest("cat", 2),
            "sheet.png",
            (1536, 2288),
        );
        let pets = list_all(&root.join("mine"), Some(&root.join("codex")));
        let got: Vec<_> = pets
            .iter()
            .map(|p| (p.manifest.id.as_str(), p.source()))
            .collect();
        assert_eq!(
            got,
            [("bee", PetSource::Imported), ("cat", PetSource::Codex)]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn import_copies_a_valid_pet_and_leaves_the_source_untouched() {
        let root = scratch("import");
        let src = root.join("download");
        write_pet(&src, &manifest("bee", 2), "sheet.png", (1536, 2288));
        let pet = import_package(&src, &root.join("pets")).unwrap();
        assert_eq!(pet.dir().unwrap(), root.join("pets/bee"));
        assert_eq!(pet.source(), PetSource::Imported);
        assert!(pet.spritesheet().unwrap().is_file());
        assert!(src.join("sheet.png").is_file());
        // Importing again replaces the earlier copy.
        assert!(import_package(&src, &root.join("pets")).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn import_replaces_case_aliases_without_recasing_the_manifest() {
        let root = scratch("case-alias");
        let src = root.join("download");
        let dest = root.join("pets");
        write_pet(&src, &manifest("Moth", 1), "sheet.png", (1536, 1872));
        let first = import_package(&src, &dest).unwrap();
        write_pet(&src, &manifest("moth", 2), "sheet.png", (1536, 2288));
        let replacement = import_package(&src, &dest).unwrap();
        let stored = fs::read(replacement.dir().unwrap().join(MANIFEST_FILE)).unwrap();
        let listed = list_packages(&dest, PetSource::Imported);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(replacement.dir(), first.dir());
        assert_eq!(replacement.manifest.id, "moth");
        assert_eq!(replacement.manifest.display_name, "moth");
        assert_eq!(stored, manifest("moth", 2).as_bytes());
        assert_eq!(listed, [replacement]);
    }

    struct DeleteFixture(PathBuf);

    impl DeleteFixture {
        fn new(name: &str) -> Self {
            Self(scratch(name))
        }
    }

    impl Drop for DeleteFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn deletes_a_large_companion_that_was_imported_from_a_folder() {
        let fixture = DeleteFixture::new("delete-large-artwork");
        let source = fixture.0.join("source");
        let store = fixture.0.join("pets");
        write_pet(&source, &manifest("moth", 1), "sheet.png", (1536, 1872));
        let original = source.join("sheet.png");
        // Keep the PNG intact and pad its file past the ZIP sharing limit.
        let len = 33 * 1024 * 1024;
        fs::OpenOptions::new()
            .write(true)
            .open(&original)
            .unwrap()
            .set_len(len)
            .unwrap();
        let installed = import_package(&source, &store).unwrap();
        let confirmed = DeleteIdentity::capture(&installed).unwrap();

        delete_package(&store, &confirmed, |_| Ok(())).unwrap();

        assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
        assert_eq!(fs::metadata(original).unwrap().len(), len);
    }

    #[test]
    fn delete_removes_an_imported_package_case_insensitively_and_keeps_other_pets() {
        let fixture = DeleteFixture::new("delete-imported");
        let source = fixture.0.join("download");
        let store = fixture.0.join("pets");
        write_pet(&source, &manifest("Moth", 1), "sheet.png", (1536, 1872));
        let imported = import_package(&source, &store).unwrap();
        // A case-equivalent replacement keeps the original folder spelling.
        write_pet(&source, &manifest("moth", 1), "sheet.png", (1536, 1872));
        let installed = import_package(&source, &store).unwrap();
        assert_eq!(installed.dir(), imported.dir());
        let confirmed = DeleteIdentity::capture(&installed).unwrap();
        let other = store.join("Bee");
        write_pet(&other, &manifest("Bee", 1), "sheet.png", (1536, 1872));

        assert_eq!(delete_package(&store, &confirmed, |_| Ok(())), Ok(()));
        assert!(!imported.dir().unwrap().exists());
        assert!(source.join(MANIFEST_FILE).is_file());
        assert_eq!(
            list_packages(&store, PetSource::Imported)[0].dir().unwrap(),
            other
        );
        assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn delete_through_a_symlinked_ancestor_keeps_siblings() {
        let fixture = DeleteFixture::new("delete-aliased-ancestor");
        let outside = fixture.0.join("outside");
        let store = outside.join("pets");
        let alias = fixture.0.join("alias");
        let moth = "Moth";
        write_pet(
            &store.join(moth),
            &manifest(moth, 1),
            "sheet.png",
            (1536, 1872),
        );
        let sibling = store.join("Bee");
        write_pet(&sibling, &manifest("Bee", 1), "sheet.png", (1536, 1872));
        let files = [sibling.join(MANIFEST_FILE), sibling.join("sheet.png")];
        let before = files.each_ref().map(|file| fs::read(file).unwrap());
        let sentinel = outside.join("sentinel");
        fs::write(&sentinel, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, &alias).unwrap();

        let aliased_store = alias.join("pets");
        let package = load_package(&aliased_store.join(moth), PetSource::Imported).unwrap();
        let confirmed = DeleteIdentity::capture(&package).unwrap();
        assert_eq!(
            delete_package(&aliased_store, &confirmed, |root| {
                assert_eq!(root, fs::canonicalize(&store).unwrap());
                Ok(())
            }),
            Ok(())
        );
        assert!(!store.join(moth).exists());
        assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
        assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
        assert_eq!(fs::read(sentinel).unwrap(), b"keep");
        assert!(fs::symlink_metadata(alias).unwrap().is_symlink());
    }

    // Simulate unusable identities reaching the defensive delete boundary.
    fn delete_with_unusable_identity(store: &Path, id: &str) -> Result<(), PetError> {
        let expected = DeleteIdentity {
            id: id.into(),
            dir: store.join(id),
            manifest_hash: 0,
            sprite_hash: 0,
        };
        delete_package(store, &expected, |_| Ok(()))
    }

    #[test]
    fn delete_rejects_parent_traversal() {
        assert_invalid_delete_id("..");
        assert_invalid_delete_id("../outside");
    }

    #[test]
    fn delete_rejects_an_absolute_id() {
        let fixture = DeleteFixture::new("delete-absolute");
        let outside = fixture.0.join("outside");
        fs::create_dir(&outside).unwrap();
        assert_invalid_delete_id(outside.to_str().unwrap());
        assert!(outside.is_dir());
    }

    #[test]
    fn delete_rejects_hidden_and_staging_names() {
        for id in [".hidden", ".moth-1-0.importing", ".moth-1-0.trash"] {
            let fixture = DeleteFixture::new("delete-hidden");
            fs::create_dir(fixture.0.join(id)).unwrap();
            assert_eq!(
                delete_with_unusable_identity(&fixture.0, id),
                Err(PetError::InvalidId(id.into()))
            );
            assert!(fixture.0.join(id).is_dir());
            assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
        }
    }

    fn assert_invalid_delete_id(id: &str) {
        let fixture = DeleteFixture::new("delete-invalid");
        let store = fixture.0.join("pets");
        fs::create_dir(&store).unwrap();
        fs::write(fixture.0.join("outside"), b"keep").unwrap();
        assert_eq!(
            delete_with_unusable_identity(&store, id),
            Err(PetError::InvalidId(id.into()))
        );
        assert_eq!(fs::read(fixture.0.join("outside")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    }

    #[test]
    fn delete_rejects_invalid_id_characters_and_lengths() {
        for id in ["", "a/b", "a\\b", "a:b", "a b", &"x".repeat(MAX_ID_LEN + 1)] {
            assert_invalid_delete_id(id);
        }
    }

    #[test]
    fn delete_rejects_a_missing_id_without_creating_anything() {
        let fixture = DeleteFixture::new("delete-missing");
        assert_eq!(
            delete_with_unusable_identity(&fixture.0, "moth"),
            Err(PetError::ChangedSinceConfirmation)
        );
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn delete_refuses_a_symlinked_companion_without_touching_its_target() {
        let fixture = DeleteFixture::new("delete-symlink-child");
        let outside = fixture.0.join("outside");
        let store = fixture.0.join("pets");
        fs::create_dir(&outside).unwrap();
        fs::create_dir(&store).unwrap();
        fs::write(outside.join("sentinel"), b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, store.join("Moth")).unwrap();
        assert!(
            matches!(delete_with_unusable_identity(&store, "moth"), Err(PetError::Delete(reason)) if reason.contains("regular folder"))
        );
        assert!(
            fs::symlink_metadata(store.join("Moth"))
                .unwrap()
                .is_symlink()
        );
        assert_eq!(fs::read(outside.join("sentinel")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn delete_refuses_a_symlinked_store_without_touching_its_target() {
        let fixture = DeleteFixture::new("delete-symlink-root");
        let outside = fixture.0.join("outside");
        fs::create_dir_all(outside.join("moth")).unwrap();
        let store = fixture.0.join("pets");
        std::os::unix::fs::symlink(&outside, &store).unwrap();
        for candidate in [&store, &store.join(".")] {
            assert!(
                matches!(delete_with_unusable_identity(candidate, "moth"), Err(PetError::Delete(reason)) if reason.contains("regular folder"))
            );
        }
        assert!(fs::symlink_metadata(&store).unwrap().is_symlink());
        assert!(outside.join("moth").is_dir());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    }

    #[test]
    fn import_rejects_an_invalid_pet_without_writing_anything() {
        let root = scratch("import-bad");
        let src = root.join("download");
        write_pet(&src, &manifest("bee", 2), "sheet.png", (1536, 1872));
        let dest = root.join("pets");
        assert!(matches!(
            import_package(&src, &dest),
            Err(PetError::Dimensions { .. })
        ));
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_take_the_spritesheet_out_of_the_folder() {
        let root = scratch("symlink");
        write_pet(
            &root.join("outside"),
            &manifest("x", 2),
            "sheet.png",
            (1536, 2288),
        );
        let pet = root.join("pet");
        fs::create_dir_all(&pet).unwrap();
        fs::write(
            pet.join(MANIFEST_FILE),
            r#"{"id":"bee","spriteVersionNumber":2,"spritesheetPath":"art/sheet.png"}"#,
        )
        .unwrap();
        std::os::unix::fs::symlink(root.join("outside"), pet.join("art")).unwrap();
        assert!(matches!(
            load_package(&pet, PetSource::Codex),
            Err(PetError::UnsafePath(_))
        ));
        fs::remove_file(pet.join("art")).unwrap();
        std::os::unix::fs::symlink(root.join("outside/sheet.png"), pet.join("art")).unwrap();
        let direct = r#"{"id":"bee","spriteVersionNumber":2,"spritesheetPath":"art"}"#;
        fs::write(pet.join(MANIFEST_FILE), direct).unwrap();
        assert!(matches!(
            load_package(&pet, PetSource::Codex),
            Err(PetError::Spritesheet(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn codex_pets_dir_prefers_codex_home() {
        let home = Path::new("/home/u");
        assert_eq!(
            codex_pets_dir(Some("/opt/codex"), Some(home)),
            Some(PathBuf::from("/opt/codex/pets"))
        );
        assert_eq!(
            codex_pets_dir(Some("  "), Some(home)),
            Some(PathBuf::from("/home/u/.codex/pets"))
        );
        assert_eq!(codex_pets_dir(None, None), None);
    }

    #[test]
    fn state_priorities() {
        let base = AgentSignals::default();
        assert_eq!(state_for(base), PetState::Idle);
        let running = AgentSignals {
            running: true,
            ..base
        };
        assert_eq!(state_for(running), PetState::Running);
        assert_eq!(
            state_for(AgentSignals {
                awaiting_user: true,
                reviewing: true,
                ..running
            }),
            PetState::Waiting
        );
        assert_eq!(
            state_for(AgentSignals {
                reviewing: true,
                ..running
            }),
            PetState::Review
        );
        assert_eq!(
            state_for(AgentSignals {
                failed_ago_ms: Some(0),
                ..running
            }),
            PetState::Running
        );
        assert_eq!(
            state_for(AgentSignals {
                failed_ago_ms: Some(FAILED_HOLD_MS - 1),
                ..base
            }),
            PetState::Failed
        );
        assert_eq!(
            state_for(AgentSignals {
                failed_ago_ms: Some(FAILED_HOLD_MS),
                ..base
            }),
            PetState::Idle
        );
    }

    #[test]
    fn background_work_ranks_below_the_turn_and_above_a_recent_failure() {
        let background = AgentSignals {
            background: true,
            ..AgentSignals::default()
        };
        assert_eq!(state_for(background), PetState::Jumping);
        assert_eq!(
            state_for(AgentSignals {
                failed_ago_ms: Some(0),
                ..background
            }),
            PetState::Jumping
        );
        for (signals, expected) in [
            (
                AgentSignals {
                    running: true,
                    ..background
                },
                PetState::Running,
            ),
            (
                AgentSignals {
                    reviewing: true,
                    ..background
                },
                PetState::Review,
            ),
            (
                AgentSignals {
                    awaiting_user: true,
                    ..background
                },
                PetState::Waiting,
            ),
        ] {
            assert_eq!(state_for(signals), expected);
        }
    }

    #[test]
    fn merged_signals_keep_every_flag_and_the_most_recent_failure() {
        let none = AgentSignals::merge([]);
        assert_eq!(none, AgentSignals::default());
        assert_eq!(state_for(none), PetState::Idle);

        let merged = AgentSignals::merge([
            AgentSignals {
                failed_ago_ms: Some(3_000),
                ..AgentSignals::default()
            },
            AgentSignals {
                background: true,
                failed_ago_ms: Some(500),
                ..AgentSignals::default()
            },
            AgentSignals {
                awaiting_user: true,
                ..AgentSignals::default()
            },
            AgentSignals {
                running: true,
                reviewing: true,
                ..AgentSignals::default()
            },
        ]);
        assert_eq!(
            merged,
            AgentSignals {
                running: true,
                awaiting_user: true,
                reviewing: true,
                background: true,
                failed_ago_ms: Some(500),
            }
        );
        assert_eq!(state_for(merged), PetState::Waiting);

        // An idle agent elsewhere doesn't calm a busy one.
        let busy = AgentSignals::merge([
            AgentSignals::default(),
            AgentSignals {
                background: true,
                ..AgentSignals::default()
            },
        ]);
        assert_eq!(state_for(busy), PetState::Jumping);
    }

    #[test]
    fn rows_and_frame_counts_follow_the_codex_contract() {
        let table = [
            (PetState::Idle, 0, 6),
            (PetState::Jumping, 4, 5),
            (PetState::Failed, 5, 8),
            (PetState::Waiting, 6, 6),
            (PetState::Running, 7, 6),
            (PetState::Review, 8, 6),
        ];
        for (state, row, frames) in table {
            assert_eq!(state.row(), row);
            assert_eq!(state.durations().len(), frames);
        }
    }

    #[test]
    fn jumping_follows_the_contract_timing_and_loop() {
        for column in 0..5 {
            let at = u64::from(column) * 140;
            let duration = if column == 4 { 280 } else { 140 };
            let cell = Cell { column, row: 4 };
            assert_eq!(
                frame_at(PetState::Jumping, at, false),
                (cell, Some(duration))
            );
        }
        assert_eq!(
            frame_at(PetState::Jumping, 840, false),
            frame_at(PetState::Jumping, 0, false)
        );
    }

    #[test]
    fn drag_animation_rows_follow_the_contract_timing_and_loop() {
        for (state, row) in [(PetState::RunningRight, 1), (PetState::RunningLeft, 2)] {
            for column in 0..8 {
                let at = u64::from(column) * 120;
                let duration = if column == 7 { 220 } else { 120 };
                let cell = Cell { column, row };
                assert_eq!(frame_at(state, at, false), (cell, Some(duration)));
                assert_eq!(frame_at(state, at + duration - 1, false), (cell, Some(1)));
            }
            assert_eq!(frame_at(state, 1060, false), frame_at(state, 0, false));
        }
    }

    #[test]
    fn look_sectors_use_screen_coordinates_and_round_to_nearest() {
        for (dx, dy, row, column) in [
            (0., -30., 9, 0),
            (30., 0., 9, 4),
            (0., 30., 10, 0),
            (-30., 0., 10, 4),
            (30., -30., 9, 2),
        ] {
            assert_eq!(look_cell(dx, dy, 10.), Some(Cell { column, row }));
        }
        for (angle, row, column) in [
            (11.24_f32, 9, 0),
            (11.25, 9, 0),
            (11.26, 9, 1),
            (-11.26, 10, 7),
            (-11.25, 9, 0),
            (-11.24, 9, 0),
        ] {
            let radians = angle.to_radians();
            assert_eq!(
                look_cell(30. * radians.sin(), -30. * radians.cos(), 10.),
                Some(Cell { column, row })
            );
        }
        assert_eq!(look_cell(6., 7., 10.), None);
        assert_eq!(look_cell(0., 0., 0.), None);
        assert_eq!(look_cell(8., 8., 10.), Some(Cell { column: 6, row: 9 }));
    }

    #[test]
    fn settings_position_round_trips_and_is_optional() {
        let mut json = serde_json::json!({
            "enabled": true, "pet": "lisha", "size": "large",
            "messages": "states", "sound": {"enabled": false, "volume": 0.5}
        });
        let legacy = Settings::from_json(&json);
        assert_eq!(legacy.position, None);
        assert_eq!(legacy.place, Place::Window);
        assert_eq!(legacy.desktop_position, None);
        assert_eq!(legacy.to_json(), json);
        json["position"] = serde_json::json!({"right": 12.5, "bottom": 48.25});
        let positioned = Settings::from_json(&json);
        assert_eq!(positioned.position, Some((12.5, 48.25)));
        assert_eq!(positioned.to_json(), json);
    }

    #[test]
    fn desktop_placement_and_position_round_trip_independently_of_the_window_offset() {
        let json = serde_json::json!({
            "enabled": true, "pet": "lisha", "size": "large", "place": "desktop",
            "messages": "states", "sound": {"enabled": false, "volume": 0.5},
            "position": {"right": 12.5, "bottom": 48.25},
            "desktopPosition": {"x": -240.5, "y": 84.25}
        });
        let parsed = Settings::from_json(&json);
        assert_eq!(parsed.place, Place::Desktop);
        assert_eq!(parsed.position, Some((12.5, 48.25)));
        assert_eq!(parsed.desktop_position, Some((-240.5, 84.25)));
        assert_eq!(parsed.to_json(), json);
        let mut json = json;
        json["place"] = "window".into();
        let parsed = Settings::from_json(&json);
        assert_eq!(parsed.place, Place::Window);
        assert_eq!(Settings::from_json(&parsed.to_json()), parsed);
        json["place"] = "unknown".into();
        json["desktopPosition"] = serde_json::json!({"x": 1e100, "y": 0});
        assert_eq!(Settings::from_json(&json).place, Place::Window);
        assert_eq!(Settings::from_json(&json).desktop_position, None);
    }

    #[test]
    fn desktop_popup_keeps_its_logical_size_across_windows_dpi_changes() {
        let sprite = sprite_size(PetSize::LARGE.scale());
        assert_eq!(sprite, (144., 156.));
        assert_eq!(sprite.0 * 208., sprite.1 * 192.);
        let logical = (244., sprite.1 + 48. + 4.);
        let origin_before = (700., 100.);
        let origin_after = (1000., 100.);
        for target_scale in [1.5, 2.] {
            let areas = [
                DesktopArea {
                    origin: (0., 0.),
                    size: (1000., 800.),
                    scale: 1.,
                },
                DesktopArea {
                    origin: (1000., 0.),
                    size: (1200., 900.),
                    scale: target_scale,
                },
            ];
            let before = desktop_origin(Some(origin_before), logical, &areas).unwrap();
            let after = desktop_origin(Some(origin_after), logical, &areas).unwrap();
            assert!(before.0 < areas[1].origin.0);
            assert_eq!(after, origin_after);
            assert_eq!(desktop_size_update(logical, logical, 1.), None);

            // The move itself preserves the physical extent until the DPI update.
            let native = desktop_size_update(logical, logical, target_scale).unwrap_or(logical);
            assert_eq!((native.0 / target_scale, native.1 / target_scale), logical);
            assert_eq!(desktop_size_update(native, logical, target_scale), None);
            assert_eq!(desktop_size_update(native, logical, 1.), Some(logical));
        }
    }

    #[test]
    fn desktop_popup_size_in_appkit_points_does_not_use_the_backing_scale() {
        let sprite = sprite_size(PetSize::LARGE.scale());
        let logical = (244., sprite.1 + 48. + 4.);
        let before = (700., 100.);
        let after = (1000., 100.);
        let areas = [
            DesktopArea {
                origin: (0., 0.),
                size: (1000., 800.),
                scale: 1.,
            },
            DesktopArea {
                origin: (1000., 0.),
                size: (1200., 900.),
                scale: 1.,
            },
        ];
        assert_eq!(desktop_origin(Some(before), logical, &areas), Some(before));
        assert_eq!(desktop_origin(Some(after), logical, &areas), Some(after));
        // On both the 1x and 2x displays the sample and requested size are points.
        assert_eq!(desktop_size_update(logical, logical, 1.), None);
        assert_eq!(
            desktop_size_update((122., 104.), logical, 1.),
            Some(logical)
        );
        assert_eq!(desktop_size_update((244., 166.), (244., 166.4), 1.), None);
    }

    #[test]
    fn desktop_backing_refreshes_on_initial_observation_and_scale_changes() {
        assert!(desktop_backing_needs_refresh(None, 2., 2., Some(2.)));
        // Even agreeing scales don't prove that the drawable extent was updated.
        for (before, after) in [(1., 2.), (2., 1.)] {
            assert!(desktop_backing_needs_refresh(
                Some(before),
                after,
                after,
                Some(after)
            ));
        }
    }

    #[test]
    fn desktop_backing_refreshes_when_either_side_missed_the_change() {
        assert!(desktop_backing_needs_refresh(Some(2.), 2., 1., Some(2.)));
        assert!(desktop_backing_needs_refresh(Some(2.), 2., 2., Some(1.)));
        assert!(!desktop_backing_needs_refresh(Some(2.), 2., 2., Some(2.)));
        assert!(!desktop_backing_needs_refresh(Some(2.), 2., 2., None));
        assert!(!desktop_backing_needs_refresh(Some(2.), 0., 2., Some(2.)));
        assert!(!desktop_backing_needs_refresh(
            Some(2.),
            f32::NAN,
            2.,
            Some(2.)
        ));
    }

    #[test]
    fn desktop_origin_fits_the_entire_pet_to_a_visible_display() {
        let areas = [
            DesktopArea {
                origin: (0., 24.),
                size: (800., 576.),
                scale: 1.,
            },
            DesktopArea {
                origin: (-600., -280.),
                size: (600., 480.),
                scale: 2.,
            },
        ];
        let pet = (100., 120.);
        assert_eq!(desktop_origin(None, pet, &areas), Some((700., 480.)));
        assert_eq!(
            desktop_origin(Some((-300., -70.)), pet, &areas),
            Some((-300., -70.))
        );
        assert_eq!(
            desktop_origin(Some((-10., -200.)), pet, &areas),
            Some((-200., -200.))
        );
        assert_eq!(
            desktop_origin(Some((-900., -400.)), pet, &areas),
            Some((-600., -280.))
        );
        assert_eq!(
            desktop_origin(Some((900., 850.)), pet, &areas),
            Some((700., 480.))
        );
        assert_eq!(desktop_origin(None, (900., 800.), &areas), Some((0., 24.)));
        assert_eq!(desktop_origin(None, pet, &[]), None);
    }

    #[test]
    fn pet_offset_is_clamped_to_available_window_space() {
        let size = (100., 120.);
        let window = (420., 300.);
        assert_eq!(clamp_offset((18., 132.), size, window), (18., 132.));
        assert_eq!(clamp_offset((-4., 201.), size, window), (0., 180.));
        assert_eq!(clamp_offset((350., -5.), size, window), (320., 0.));
        assert_eq!(clamp_offset((9., 5.), size, (80., 110.)), (0., 0.));
    }

    #[test]
    fn drag_keeps_its_last_horizontal_direction_on_vertical_moves() {
        let right = drag_state(2., PetState::Idle);
        assert_eq!(right, PetState::RunningRight);
        assert_eq!(drag_state(0., right), right);
        let left = drag_state(-2., right);
        assert_eq!(left, PetState::RunningLeft);
        assert_eq!(drag_state(0., left), left);
        assert_eq!(drag_state(0., PetState::Idle), PetState::Idle);
    }

    #[test]
    fn idle_frames_follow_the_contract_timing_and_loop() {
        let at = |ms| frame_at(PetState::Idle, ms, false);
        assert_eq!(at(0), (Cell { column: 0, row: 0 }, Some(280)));
        assert_eq!(at(279), (Cell { column: 0, row: 0 }, Some(1)));
        assert_eq!(at(280), (Cell { column: 1, row: 0 }, Some(110)));
        assert_eq!(at(780), (Cell { column: 5, row: 0 }, Some(320)));
        // 280+110+110+140+140+320 = 1100: the loop starts again.
        assert_eq!(at(1100), at(0));
    }

    #[test]
    fn reduced_motion_holds_the_first_idle_frame() {
        for state in [
            PetState::Running,
            PetState::RunningRight,
            PetState::RunningLeft,
            PetState::Failed,
            PetState::Idle,
        ] {
            assert_eq!(
                frame_at(state, 12_345, true),
                (Cell { column: 0, row: 0 }, None)
            );
        }
    }

    fn assistant(error: Option<&str>) -> Item {
        Item::Assistant {
            blocks: Vec::new(),
            streaming: false,
            error: error.map(str::to_string),
        }
    }

    fn tool(name: &str, args: serde_json::Value, status: ToolStatus) -> Item {
        Item::Tool {
            call_id: "c".into(),
            name: name.into(),
            args,
            status,
            output: String::new(),
            images: Vec::new(),
            details: serde_json::Value::Null,
            duration_ms: None,
        }
    }

    fn user() -> Item {
        Item::User {
            text: "hi".into(),
            images: Vec::new(),
        }
    }

    #[test]
    fn a_turn_fails_only_when_its_last_answer_errored() {
        assert!(!last_turn_failed(&[]));
        assert!(last_turn_failed(&[user(), assistant(Some("rate limited"))]));
        assert!(!last_turn_failed(&[user(), assistant(Some("Aborted"))]));
        assert!(!last_turn_failed(&[user(), assistant(None)]));
        // A tool failing along the way, then a good answer: no failure.
        let failed_tool = tool("bash", serde_json::Value::Null, ToolStatus::Failed);
        assert!(!last_turn_failed(&[user(), failed_tool, assistant(None)]));
        // A new message starts a new turn.
        assert!(!last_turn_failed(&[assistant(Some("boom")), user()]));
    }

    #[test]
    fn reviewing_follows_running_review_tools() {
        let review_ui = serde_json::json!({"kind": "review"});
        let table_ui = serde_json::json!({"kind": "table"});
        let null = serde_json::Value::Null;
        assert!(reviewing(&[tool(
            "gentle_review",
            null.clone(),
            ToolStatus::Running
        )]));
        assert!(reviewing(&[tool(
            "gentle_ui",
            review_ui.clone(),
            ToolStatus::Running
        )]));
        assert!(!reviewing(&[tool(
            "gentle_ui",
            review_ui,
            ToolStatus::Done
        )]));
        assert!(!reviewing(&[tool(
            "gentle_ui",
            table_ui,
            ToolStatus::Running
        )]));
        assert!(!reviewing(&[tool("bash", null, ToolStatus::Running)]));
    }

    #[test]
    fn settings_round_trip_and_default_off() {
        let off = Settings::from_json(&serde_json::Value::Null);
        assert_eq!(off, Settings::default());
        assert!(!off.enabled);
        assert_eq!(off.size, PetSize::MEDIUM);
        let on = Settings {
            enabled: true,
            pet: Some("lisha".into()),
            size: PetSize::LARGE,
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&on.to_json()), on);
        let blank = serde_json::json!({"enabled": true, "pet": " ", "size": "huge"});
        let parsed = Settings::from_json(&blank);
        assert_eq!((parsed.pet, parsed.size), (None, PetSize::MEDIUM));
    }

    #[test]
    fn size_settings_keep_legacy_presets() {
        for (key, scale) in [("small", 0.4), ("medium", 0.55), ("large", 0.75)] {
            let settings = Settings::from_json(&serde_json::json!({"size": key}));
            assert_eq!(settings.size.scale(), scale);
            assert_eq!(settings.to_json()["size"], key);
        }
    }

    #[test]
    fn size_settings_round_trip_custom_percentage() {
        let settings = Settings::from_json(&serde_json::json!({"size": 113}));
        assert_eq!(settings.size.scale(), 1.13);
        assert_eq!(settings.to_json()["size"], 113);
        assert_eq!(Settings::from_json(&settings.to_json()), settings);
    }

    #[test]
    fn size_settings_clamp_numbers_and_fall_back_for_invalid_types() {
        use serde_json::json;

        for (input, expected) in [
            (json!(-10), 25),
            (json!(25), 25),
            (json!(150), 150),
            (json!(900), 150),
        ] {
            let settings = Settings::from_json(&json!({"size": input}));
            assert_eq!(settings.to_json()["size"], expected);
            assert_eq!(settings.size.scale(), expected as f32 / 100.);
        }
        for input in [json!(null), json!(true), json!("oops"), json!([])] {
            let settings = Settings::from_json(&json!({"size": input}));
            assert_eq!(settings.size.scale(), 0.55);
            assert_eq!(settings.to_json()["size"], "medium");
        }
    }

    #[test]
    fn voice_settings_round_trip_and_old_json_defaults() {
        let old = Settings::from_json(&serde_json::json!({"enabled": true, "size": "large"}));
        assert!(old.enabled);
        assert_eq!(old.size, PetSize::LARGE);
        assert_eq!(old.to_json()["messages"], "states");
        assert_eq!(
            old.to_json()["sound"],
            serde_json::json!({"enabled": false, "volume": 0.5})
        );

        let mut json = old.to_json();
        json["messages"] = "all".into();
        json["sound"] = serde_json::json!({"enabled": true, "volume": 0.25});
        assert_eq!(Settings::from_json(&json).to_json(), json);
    }

    #[test]
    fn pick_prefers_the_chosen_pet_and_falls_back_to_the_first() {
        let pet = |id: &str| PetPackage {
            manifest: parse_manifest(&manifest(id, 2)).unwrap(),
            location: PetLocation::Codex(PathBuf::from(id)),
        };
        let pets = [pet("ant"), pet("bee")];
        let mut settings = Settings::default();
        assert_eq!(settings.pick(&pets).unwrap().manifest.id, "ant");
        settings.pet = Some("bee".into());
        assert_eq!(settings.pick(&pets).unwrap().manifest.id, "bee");
        settings.pet = Some("gone".into());
        assert_eq!(settings.pick(&pets).unwrap().manifest.id, "ant");
        assert!(settings.pick(&[]).is_none());
    }

    #[test]
    fn cell_rect_is_in_atlas_pixels() {
        assert_eq!(Cell { column: 2, row: 7 }.rect(), (384, 1456, 192, 208));
    }
}
