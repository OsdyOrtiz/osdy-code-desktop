//! Codex-compatible animated pets: the package format, its validation and
//! which atlas cell to show for an agent state at a given moment.
//!
//! A pet is a folder with a `pet.json` manifest and a spritesheet. Version 2
//! sheets are 8 columns by 11 rows of 192x208 cells (1536x2288); version 1
//! sheets have the first 9 rows only (1536x1872). Rows 0-8 are animation
//! states; rows 9-10 hold 16 look directions, not used yet.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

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
    /// Installed for Codex; read, never written.
    Codex,
}

/// A pet folder whose manifest and spritesheet passed validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetPackage {
    pub manifest: PetManifest,
    pub dir: PathBuf,
    pub source: PetSource,
}

impl PetPackage {
    /// The spritesheet file.
    pub fn spritesheet(&self) -> PathBuf {
        self.dir.join(&self.manifest.spritesheet_path)
    }
}

/// Reads and validates the pet in `dir`: manifest, path and atlas size (read
/// from the image header, without decoding the pixels).
pub fn load_package(dir: &Path, source: PetSource) -> Result<PetPackage, PetError> {
    let manifest_path = dir.join(MANIFEST_FILE);
    let size = fs::metadata(&manifest_path)
        .map_err(|e| PetError::Manifest(e.to_string()))?
        .len();
    if size > MAX_MANIFEST_BYTES {
        return Err(PetError::Manifest(format!("{size} bytes is too large")));
    }
    let text = fs::read_to_string(&manifest_path).map_err(|e| PetError::Manifest(e.to_string()))?;
    let manifest = parse_manifest(&text)?;
    let package = PetPackage {
        manifest,
        dir: dir.to_path_buf(),
        source,
    };
    let sheet = package.spritesheet();
    // A symlink could point the sheet outside the folder.
    let meta = fs::symlink_metadata(&sheet).map_err(|e| PetError::Spritesheet(e.to_string()))?;
    if !meta.is_file() {
        return Err(PetError::Spritesheet("not a regular file".into()));
    }
    let (width, height) = image::ImageReader::open(&sheet)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| PetError::Spritesheet(e.to_string()))?
        .into_dimensions()
        .map_err(|e| PetError::Spritesheet(e.to_string()))?;
    check_dimensions(package.manifest.version, width, height)?;
    Ok(package)
}

/// Every valid pet directly under `root`, sorted by display name. Folders that
/// fail validation are skipped; a missing root yields none.
pub fn list_packages(root: &Path, source: PetSource) -> Vec<PetPackage> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut pets: Vec<PetPackage> = entries
        .flatten()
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
    let mut pets = list_packages(imported_root, PetSource::Imported);
    if let Some(codex_root) = codex_root {
        for pet in list_packages(codex_root, PetSource::Codex) {
            if !pets.iter().any(|p| p.manifest.id == pet.manifest.id) {
                pets.push(pet);
            }
        }
    }
    pets
}

/// The Codex pets folder: `$CODEX_HOME/pets`, else `~/.codex/pets`.
pub fn codex_pets_dir(codex_home: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match codex_home.map(str::trim).filter(|v| !v.is_empty()) {
        Some(codex_home) => Some(Path::new(codex_home).join("pets")),
        None => home.map(|home| home.join(".codex").join("pets")),
    }
}

/// Validates the pet in `source_dir` and copies its manifest and spritesheet
/// into `dest_root/<id>/`, replacing an earlier import of the same id.
pub fn import_package(source_dir: &Path, dest_root: &Path) -> Result<PetPackage, PetError> {
    let source = load_package(source_dir, PetSource::Imported)?;
    let io_err = |e: io::Error| PetError::Spritesheet(e.to_string());
    let dest = dest_root.join(&source.manifest.id);
    // Copy into a sibling first so a failed copy never leaves half a pet.
    let staging = dest_root.join(format!(".{}.importing", source.manifest.id));
    let _ = fs::remove_dir_all(&staging);
    let sheet_dest = staging.join(&source.manifest.spritesheet_path);
    if let Some(parent) = sheet_dest.parent() {
        fs::create_dir_all(parent).map_err(io_err)?;
    }
    let copied = fs::copy(source_dir.join(MANIFEST_FILE), staging.join(MANIFEST_FILE))
        .and_then(|_| fs::copy(source.spritesheet(), &sheet_dest));
    if let Err(e) = copied {
        let _ = fs::remove_dir_all(&staging);
        return Err(io_err(e));
    }
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(io_err)?;
    }
    fs::rename(&staging, &dest).map_err(io_err)?;
    load_package(&dest, PetSource::Imported)
}

/// The animation a pet plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetState {
    Idle,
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
            Self::Running => &[120, 120, 120, 120, 120, 220],
            Self::Waiting => &[150, 150, 150, 150, 150, 260],
            Self::Failed => &[140, 140, 140, 140, 140, 140, 140, 240],
            Self::Review => &[150, 150, 150, 150, 150, 280],
        }
    }
}

/// What the visible tab's agent is doing, as the pet needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentSignals {
    /// A turn is in progress.
    pub running: bool,
    /// A question, dialog or approval waits for the person.
    pub awaiting_user: bool,
    /// A review is in progress.
    pub reviewing: bool,
    /// Milliseconds since the last turn ended in an error, if it did.
    pub failed_ago_ms: Option<u64>,
}

/// The animation for the agent's situation. Asking the person wins over
/// everything, a review over plain work, and a recent failure shows only
/// while nothing else is going on.
pub fn state_for(signals: AgentSignals) -> PetState {
    if signals.awaiting_user {
        PetState::Waiting
    } else if signals.reviewing {
        PetState::Review
    } else if signals.running {
        PetState::Running
    } else if signals
        .failed_ago_ms
        .is_some_and(|ago| ago < FAILED_HOLD_MS)
    {
        PetState::Failed
    } else {
        PetState::Idle
    }
}

/// One atlas cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            .map(|p| (p.manifest.id.as_str(), p.source))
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
        assert_eq!(pet.dir, root.join("pets/bee"));
        assert_eq!(pet.source, PetSource::Imported);
        assert!(pet.spritesheet().is_file());
        assert!(src.join("sheet.png").is_file());
        // Importing again replaces the earlier copy.
        assert!(import_package(&src, &root.join("pets")).is_ok());
        let _ = fs::remove_dir_all(&root);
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
    fn rows_and_frame_counts_follow_the_codex_contract() {
        let table = [
            (PetState::Idle, 0, 6),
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
        for state in [PetState::Running, PetState::Failed, PetState::Idle] {
            assert_eq!(
                frame_at(state, 12_345, true),
                (Cell { column: 0, row: 0 }, None)
            );
        }
    }

    #[test]
    fn cell_rect_is_in_atlas_pixels() {
        assert_eq!(Cell { column: 2, row: 7 }.rect(), (384, 1456, 192, 208));
    }
}
