//! Pets: a Codex-compatible animated companion in the window's corner that
//! animates from what every agent is doing ([`activity`]) and speaks for the
//! visible tab's agent. The package format, its
//! validation and the timing rules are `gentle_core::pets`; this module keeps
//! the pets found, the chosen one's decoded frames and the settings
//! (the Pets screen, `pets` in the app's `settings.json`).
//!
//! Imported copies live in `<app data dir>/pets/`. Included companions live
//! in the binary, and `${CODEX_HOME:-~/.codex}/pets/` is read-only.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, Cursor, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gentle_core::pets::{
    self, COLUMNS, Cell, DeleteIdentity, PetError, PetLocation, PetPackage, PetSize, PetSource,
    PetState, Settings, SpriteVersion,
};
use gpui_kit::*;

use crate::shared::{data_dir, themes};

mod activity;
mod builtin;
mod collection;
mod creation;
#[cfg(any(target_os = "macos", windows))]
pub(super) mod desktop;
pub mod hatch;
mod overlay;
mod screen;
mod stage;
mod voice;

#[cfg(any(target_os = "macos", windows))]
pub(crate) use desktop::{close as close_desktop, is_window as is_desktop_window, window_closed};

#[cfg(test)]
pub(crate) use activity::signals;
pub(crate) use activity::{forget, report};
pub use overlay::{PetOverlay, Turn};
pub(crate) use screen::{Studio, select};

/// Key of the app's `settings.json`.
const KEY: &str = "pets";

/// The animations the pet plays now; their cells are the ones decoded.
const STATES: [PetState; 8] = [
    PetState::Idle,
    PetState::RunningRight,
    PetState::RunningLeft,
    PetState::Jumping,
    PetState::Running,
    PetState::Waiting,
    PetState::Failed,
    PetState::Review,
];

/// The chosen pet's frames, ready to paint.
pub struct Sheet {
    package: PetPackage,
    version: SpriteVersion,
    cells: HashMap<Cell, Arc<RenderImage>>,
}

impl Sheet {
    pub fn cell(&self, cell: Cell) -> Option<Arc<RenderImage>> {
        self.cells.get(&cell).cloned()
    }

    pub(crate) fn package(&self) -> &PetPackage {
        &self.package
    }
}

/// The phone's Pal (docs/remote-protocol.md, Pal): the one on screen now,
/// and what it plays for every agent when nobody drags it.
pub(crate) fn remote(cx: &App) -> Option<(Arc<Sheet>, PetState)> {
    Some((sheet(cx)?, pets::state_for(activity::signals(cx))))
}

/// The package's spritesheet as stored, for phones; at most
/// [`gentle_core::remote::pal::MAX_SPRITE_BYTES`].
pub(crate) fn sprite_file(package: &PetPackage) -> Result<Cow<'static, [u8]>, String> {
    use gentle_core::remote::pal::MAX_SPRITE_BYTES;
    let bytes = match &package.location {
        PetLocation::Builtin(files) => Cow::Borrowed(files.spritesheet),
        PetLocation::Imported(dir) | PetLocation::Codex(dir) => {
            let file = std::fs::File::open(dir.join(&package.manifest.spritesheet_path))
                .map_err(|error| error.to_string())?;
            let mut bytes = Vec::new();
            file.take(MAX_SPRITE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            Cow::Owned(bytes)
        }
    };
    if bytes.len() as u64 > MAX_SPRITE_BYTES {
        return Err(format!("the spritesheet is over {MAX_SPRITE_BYTES} bytes"));
    }
    Ok(bytes)
}

/// Validate the same bytes that will be offered for a catalog preview; a
/// package can have changed since the library checked its atlas header.
pub(crate) fn valid_preview_atlas(package: &PetPackage, bytes: &[u8]) -> bool {
    let (width, height) = package.manifest.version.atlas_size();
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    let mut reader = image::ImageReader::new(Cursor::new(bytes));
    reader.limits(limits);
    read_atlas(reader).is_ok_and(|atlas| atlas.dimensions() == (width, height))
}

pub struct Pets {
    settings: Settings,
    /// Live slider position until release; other settings writes ignore it.
    preview_size: Option<PetSize>,
    /// All packages in source order, including hidden or shadowed ones.
    found: Vec<PetPackage>,
    packages: Vec<PetPackage>,
    /// Completion of the last queued settings write.
    saved: Option<async_channel::Receiver<()>>,
    sheet: Option<Arc<Sheet>>,
    /// Bumped on every reload so a slow decode never replaces a newer one.
    generation: u64,
    decoding: Option<PetPackage>,
    scan: u64,
    import_notice: Option<ImportNotice>,
    /// The Leasing TI collection is downloading.
    downloading: bool,
    deletion: Option<Deletion>,
    #[cfg(test)]
    test_store: Option<PathBuf>,
    #[cfg(all(test, unix))]
    test_codex_dir: Option<PathBuf>,
}

impl Global for Pets {}

// Folder import and Codex generation share a staging folder. Serialize
// store writes across all application windows.
static STORE: Mutex<()> = Mutex::new(());

fn with_store<T>(action: impl FnOnce() -> T) -> T {
    let _guard = STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    action()
}

#[derive(Clone)]
enum ImportNotice {
    Imported(String),
    /// How many companions of the downloaded collection were installed.
    Collection(usize),
    Error(String),
}

enum Deletion {
    Preparing,
    Running,
    Refreshing {
        package: PetPackage,
        selected: Option<Option<String>>,
        result: Result<(), PetError>,
    },
    Failed(String),
}

impl Pets {
    fn deleting(&self) -> bool {
        matches!(
            self.deletion,
            Some(Deletion::Preparing | Deletion::Running | Deletion::Refreshing { .. })
        )
    }
}

/// Where imported pets are copied.
pub fn imported_dir() -> Option<PathBuf> {
    data_dir::app().map(|dir| dir.join("pets"))
}

/// Where Codex keeps its pets.
pub fn codex_dir() -> Option<PathBuf> {
    pets::codex_pets_dir(
        std::env::var("CODEX_HOME").ok().as_deref(),
        dirs::home_dir().as_deref(),
    )
}

/// Load the saved settings and look for pets in the background.
pub fn init(cx: &mut App) {
    let path = themes::store_path();
    init_state(path.as_deref(), cx);
    #[cfg(any(target_os = "macos", windows))]
    desktop::init(cx);
    rescan(cx);
}

fn init_state(path: Option<&Path>, cx: &mut App) {
    let settings = path
        .and_then(|path| themes::read_key(path, KEY))
        .map(|value| Settings::from_json(&value))
        .unwrap_or_default();
    cx.set_global(Pets {
        settings,
        preview_size: None,
        found: Vec::new(),
        packages: Vec::new(),
        saved: None,
        sheet: None,
        generation: 0,
        decoding: None,
        scan: 0,
        import_notice: None,
        downloading: false,
        deletion: None,
        #[cfg(test)]
        test_store: None,
        #[cfg(all(test, unix))]
        test_codex_dir: None,
    });
}

#[cfg(test)]
pub(crate) use collection::{IDS as COLLECTION_IDS, TestFetch, url as collection_url};

#[cfg(test)]
pub(crate) fn init_test_catalog(store: PathBuf, cx: &mut App) {
    init_state(Some(&store), cx);
    cx.update_global::<Pets, _>(|pets, _| pets.test_store = Some(store));
    rescan(cx);
}

#[cfg(test)]
pub(crate) fn install_test_pet(store: PathBuf, cx: &mut App) {
    let version = SpriteVersion::V2;
    let package = PetPackage {
        manifest: pets::parse_manifest(
            r#"{"id":"test-pet","spriteVersionNumber":2,"spritesheetPath":"unused.webp"}"#,
        )
        .unwrap(),
        location: PetLocation::Imported(store.parent().unwrap().to_path_buf()),
    };
    let pixel = image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]));
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]));
    let cells = (0..version.rows())
        .flat_map(|row| (0..COLUMNS).map(move |column| Cell { column, row }))
        .map(|cell| (cell, image.clone()))
        .collect();
    cx.set_global(Pets {
        settings: Settings {
            enabled: true,
            pet: Some(package.manifest.id.clone()),
            ..Settings::default()
        },
        preview_size: None,
        sheet: Some(Arc::new(Sheet {
            package: package.clone(),
            version,
            cells,
        })),
        found: vec![package.clone()],
        packages: vec![package],
        saved: None,
        generation: 0,
        decoding: None,
        scan: 0,
        import_notice: None,
        downloading: false,
        deletion: None,
        test_store: Some(store),
        #[cfg(unix)]
        test_codex_dir: None,
    });
}

#[cfg(all(test, unix))]
pub(crate) fn set_test_codex_dir(path: PathBuf, cx: &mut App) {
    cx.update_global::<Pets, _>(|pets, _| pets.test_codex_dir = Some(path));
}

#[cfg(test)]
pub(crate) fn add_test_package(path: &Path, cx: &mut App) {
    let dir = path.join("source");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("pet.json"), r#"{"id":"second-pet","displayName":"Second Pet","spriteVersionNumber":1,"spritesheetPath":"atlas.png"}"#).unwrap();
    let (width, height) = SpriteVersion::V1.atlas_size();
    image::RgbaImage::new(width, height)
        .save(dir.join("atlas.png"))
        .unwrap();
    let package = pets::load_package(&dir, pets::PetSource::Codex).unwrap();
    cx.update_global::<Pets, _>(|pets, _| pets.packages.push(package));
}

#[cfg(test)]
pub(crate) fn add_remote_catalog_fixtures(cx: &mut App) {
    cx.update_global::<Pets, _>(|pets, _| {
        let missing = pets.packages[0].clone();
        let mut omitted = missing.clone();
        omitted.manifest.id = "x".repeat(513);
        pets.packages.push(omitted);
        for index in 0..50 {
            let mut row = missing.clone();
            row.manifest.id = format!("extra-{index:02}");
            row.manifest.display_name = if index == 0 {
                format!("{}xé", "é".repeat(255))
            } else {
                row.manifest.id.clone()
            };
            pets.packages.push(row);
        }
    });
}

/// Pets are off when the app's setup didn't run (views built in tests).
static OFF: std::sync::LazyLock<Settings> = std::sync::LazyLock::new(Settings::default);

pub fn settings(cx: &App) -> &Settings {
    cx.try_global::<Pets>().map_or(&OFF, |p| &p.settings)
}

fn size(cx: &App) -> PetSize {
    cx.try_global::<Pets>().map_or(PetSize::default(), |p| {
        p.preview_size.unwrap_or(p.settings.size)
    })
}

fn set_size(size: PetSize, persist: bool, cx: &mut App) {
    if !cx.has_global::<Pets>() {
        return;
    }
    if persist {
        let mut settings = settings(cx).clone();
        let changed = settings.size != size;
        if cx.global::<Pets>().preview_size.is_some() {
            cx.update_global::<Pets, _>(|p, _| p.preview_size = None);
        }
        if changed {
            settings.size = size;
            set(settings, cx);
        }
    } else if self::size(cx) != size {
        cx.update_global::<Pets, _>(|p, _| p.preview_size = Some(size));
    }
}

pub fn desktop_placement(cx: &App) -> bool {
    cfg!(any(target_os = "macos", windows)) && settings(cx).place == pets::Place::Desktop
}

pub fn packages(cx: &App) -> &[PetPackage] {
    cx.try_global::<Pets>().map_or(&[], |p| &p.packages)
}

/// The pet on screen now, when one is on and decoded.
pub fn sheet(cx: &App) -> Option<Arc<Sheet>> {
    settings(cx).enabled.then(|| preview_sheet(cx)).flatten()
}

/// The studio can show the decoded selection without showing a live Pal.
fn preview_sheet(cx: &App) -> Option<Arc<Sheet>> {
    let pets = cx.try_global::<Pets>()?;
    let sheet = pets.sheet.as_ref()?;
    (pets.settings.pick(&pets.packages) == Some(&sheet.package)).then(|| sheet.clone())
}

fn imported_store(_cx: &App) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(store) = _cx
        .try_global::<Pets>()
        .and_then(|pets| pets.test_store.as_ref())
    {
        return Some(store.parent()?.join("pets"));
    }
    imported_dir()
}

fn visible_packages(settings: &Settings, found: &[PetPackage]) -> Vec<PetPackage> {
    pets::merge_packages(
        found
            .iter()
            .filter(|pet| {
                pet.source() != PetSource::Builtin
                    || !settings.hidden_builtins.contains(&pet.manifest.id)
            })
            .cloned(),
    )
}

/// Save new settings and load the pet they pick.
pub fn set(settings: Settings, cx: &mut App) {
    cx.update_global::<Pets, _>(|p, _| {
        if p.settings.hidden_builtins != settings.hidden_builtins {
            p.packages = visible_packages(&settings, &p.found);
        }
        p.settings = settings.clone();
    });
    load_sheet(cx);
    let path = themes::store_path;
    #[cfg(test)]
    let path = || cx.global::<Pets>().test_store.clone().or_else(path);
    if let Some(path) = path() {
        let value = settings.to_json();
        let (finished, saved) = async_channel::bounded(1);
        let previous = cx.update_global::<Pets, _>(|p, _| p.saved.replace(saved));
        cx.background_executor()
            .spawn(async move {
                // A slower earlier save must not undo a newer hide or restore.
                if let Some(previous) = previous {
                    let _ = previous.recv().await;
                }
                if let Err(err) = themes::write_key(&path, KEY, value) {
                    eprintln!("gentle-shell-gpui: could not save the pet settings: {err}");
                }
                drop(finished);
            })
            .detach();
    }
}

/// Look for pets again, then load the chosen one.
pub fn rescan(cx: &mut App) {
    if !cx.has_global::<Pets>() {
        return;
    }
    let imported = imported_store(cx);
    let codex = codex_dir();
    #[cfg(test)]
    let codex = cx
        .global::<Pets>()
        .test_store
        .as_ref()
        .map_or(codex, |store| {
            store.parent().map(|path| path.join("codex-pets"))
        });
    let scan = cx.update_global::<Pets, _>(|pets, _| {
        pets.scan += 1;
        pets.scan
    });
    let task = cx.background_executor().spawn(async move {
        // Don't enumerate a partially installed package's staging folder.
        let builtins = builtin::packages();
        with_store(|| {
            imported
                .iter()
                .flat_map(|dir| pets::list_packages(dir, PetSource::Imported))
                .chain(builtins.iter().cloned())
                .chain(
                    codex
                        .iter()
                        .flat_map(|dir| pets::list_packages(dir, PetSource::Codex)),
                )
                .collect::<Vec<_>>()
        })
    });
    cx.spawn(async move |cx| {
        let found = task.await;
        cx.update(|cx| {
            if cx.global::<Pets>().scan == scan {
                let settings = cx.update_global::<Pets, _>(|p, _| {
                    let mut settings = None;
                    let packages = visible_packages(&p.settings, &found);
                    if matches!(p.deletion, Some(Deletion::Refreshing { .. }))
                        && let Some(Deletion::Refreshing {
                            package,
                            selected,
                            result,
                        }) = p.deletion.take()
                    {
                        // Do not override a choice made while deletion was running.
                        if result != Err(PetError::ChangedSinceConfirmation)
                            && !packages.contains(&package)
                            && (p.settings.pick(&p.packages) == Some(&package)
                                || selected.as_ref() == Some(&p.settings.pet))
                        {
                            let mut fallback = p.settings.clone();
                            fallback.pet =
                                Settings::fallback(&packages).map(|pet| pet.manifest.id.clone());
                            settings = Some(fallback);
                        }
                        p.deletion = result
                            .err()
                            .map(|error| Deletion::Failed(delete_error(error)));
                    }
                    p.found = found;
                    p.packages = packages;
                    settings
                });
                if let Some(settings) = settings {
                    set(settings, cx);
                } else {
                    load_sheet(cx);
                }
            }
        });
    })
    .detach();
}

fn delete_error(error: PetError) -> String {
    if error == PetError::ChangedSinceConfirmation {
        crate::shared::i18n::t("This companion changed since you confirmed; nothing was deleted.")
            .into()
    } else {
        error.to_string()
    }
}

fn report_delete_error(error: impl Into<String>, cx: &mut App) {
    cx.update_global::<Pets, _>(|p, _| p.deletion = Some(Deletion::Failed(error.into())));
}

/// Capture the imported copy that the dialog is about, not a fresh lookup
/// by ID when the person later clicks Confirm.
fn prepare_delete(package: PetPackage, window: &mut Window, cx: &mut App) {
    let PetLocation::Imported(dir) = &package.location else {
        return;
    };
    let state = cx.global::<Pets>();
    if state.deleting() || !state.packages.contains(&package) {
        return;
    }
    let Some(dest) = imported_store(cx) else {
        report_delete_error(crate::shared::i18n::t("no app data folder"), cx);
        return;
    };
    if dir.parent() != Some(dest.as_path())
        || !dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(&package.manifest.id))
    {
        report_delete_error(
            crate::shared::i18n::t("The companion is not in the app's pet store."),
            cx,
        );
        return;
    }
    // Both the store lock and the artwork read belong off the UI thread.
    cx.update_global::<Pets, _>(|p, _| p.deletion = Some(Deletion::Preparing));
    let handle = window.window_handle();
    let captured = package.clone();
    let task = cx
        .background_executor()
        .spawn(async move { with_store(|| DeleteIdentity::capture(&captured)) });
    cx.spawn(async move |cx| {
        let identity = match task.await {
            Ok(identity) => identity,
            Err(error) => {
                cx.update(|cx| report_delete_error(delete_error(error), cx));
                return;
            }
        };
        cx.update(|cx| cx.update_global::<Pets, _>(|p, _| p.deletion = None));
        let _ = handle.update(cx, |_, window, cx| {
            let state = cx.global::<Pets>();
            if state.settings.pick(&state.packages) == Some(&package) {
                screen::confirm_delete(package, identity, window, cx);
            }
        });
    })
    .detach();
}

fn delete(package: PetPackage, identity: DeleteIdentity, cx: &mut App) {
    let state = cx.global::<Pets>();
    if state.deleting() || package.source() != PetSource::Imported {
        return;
    }
    let Some(dest) = imported_store(cx) else {
        report_delete_error(crate::shared::i18n::t("no app data folder"), cx);
        return;
    };
    let selected = (state.settings.pick(&state.packages) == Some(&package))
        .then(|| state.settings.pet.clone());
    let protected = [
        codex_dir(),
        pets::codex_pets_dir(None, dirs::home_dir().as_deref()),
    ];
    #[cfg(test)]
    let protected = if state.test_store.is_some() {
        #[cfg(unix)]
        let test_codex_dir = state.test_codex_dir.clone();
        #[cfg(not(unix))]
        let test_codex_dir = None;
        [test_codex_dir, None]
    } else {
        protected
    };
    let overlap = crate::shared::i18n::t("The app's pet store overlaps the read-only Codex store.");
    cx.update_global::<Pets, _>(|p, _| p.deletion = Some(Deletion::Running));
    let task = cx.background_executor().spawn(async move {
        with_store(|| {
            pets::delete_package(&dest, &identity, |root| {
                for path in protected.into_iter().flatten() {
                    let path = match std::fs::canonicalize(path) {
                        Ok(path) => path,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(PetError::Delete(error.to_string())),
                    };
                    if stores_overlap(root, &path)
                        .map_err(|error| PetError::Delete(error.to_string()))?
                    {
                        return Err(PetError::Delete(overlap.into()));
                    }
                }
                Ok(())
            })
        })
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.update_global::<Pets, _>(|p, _| {
                p.deletion = Some(Deletion::Refreshing {
                    package,
                    selected,
                    result,
                });
            });
            rescan(cx);
        });
    })
    .detach();
}

fn stores_overlap(a: &Path, b: &Path) -> std::io::Result<bool> {
    if a.starts_with(b) || b.starts_with(a) {
        return Ok(true);
    }
    // Canonical paths may still name the same directory through a bind mount.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |path| std::fs::metadata(path).map(|m| (m.dev(), m.ino()));
        for (root, candidate) in [(a, b), (b, a)] {
            let root = identity(root)?;
            for ancestor in candidate.ancestors() {
                if identity(ancestor)? == root {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

/// Validate a folder and install it into the app's own pet store.
fn import(path: PathBuf, cx: &mut App) {
    if !cx.has_global::<Pets>() {
        return;
    }
    let Some(dest) = imported_store(cx) else {
        cx.update_global::<Pets, _>(|p, _| {
            p.import_notice = Some(ImportNotice::Error(
                crate::shared::i18n::t("no app data folder").to_owned(),
            ));
        });
        return;
    };
    cx.update_global::<Pets, _>(|p, _| p.import_notice = None);
    let task = cx.background_executor().spawn(async move {
        if is_zip(&path) && !path.is_dir() {
            return Err("Unzip the archive, then import the folder.".into());
        }
        with_store(|| pets::import_package(&path, &dest).map_err(|err| err.to_string()))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(package) => {
                cx.update_global::<Pets, _>(|p, _| {
                    p.import_notice = Some(ImportNotice::Imported(
                        package.manifest.display_name.clone(),
                    ));
                });
                select_imported(package, cx);
            }
            Err(error) => cx.update_global::<Pets, _>(|p, _| {
                p.import_notice = Some(ImportNotice::Error(error))
            }),
        });
    })
    .detach();
}

/// Select and enable a successful import, regardless of how it was created.
fn select_imported(package: PetPackage, cx: &mut App) {
    let id = package.manifest.id;
    cx.update_global::<Pets, _>(|p, _| {
        // A new import can replace a package with the same manifest and path.
        if p.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.package.manifest.id == id)
        {
            p.sheet = None;
        }
        if p.decoding
            .as_ref()
            .is_some_and(|package| package.manifest.id == id)
        {
            p.decoding = None;
            p.generation += 1;
        }
    });
    let mut settings = settings(cx).clone();
    settings.enabled = true;
    settings.pet = Some(id);
    set(settings, cx);
    rescan(cx);
}

/// Decode the chosen pet's frames in the background, unless they already are.
fn load_sheet(cx: &mut App) {
    let pets = cx.global::<Pets>();
    let Some(package) = pets.settings.pick(&pets.packages).cloned() else {
        cx.update_global::<Pets, _>(|p, _| {
            p.sheet = None;
            p.decoding = None;
            p.generation += 1;
        });
        return;
    };
    if pets.decoding.as_ref() == Some(&package) {
        return;
    }
    if pets
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.package == package)
    {
        if pets.decoding.is_some() {
            cx.update_global::<Pets, _>(|p, _| {
                p.decoding = None;
                p.generation += 1;
            });
        }
        return;
    }
    let generation = cx.update_global::<Pets, _>(|p, _| {
        p.generation += 1;
        p.decoding = Some(package.clone());
        p.generation
    });
    let task = cx.background_executor().spawn(async move {
        let cells = decode(&read_package_atlas(&package)?, package.manifest.version)?;
        Ok::<_, String>((package, cells))
    });
    cx.spawn(async move |cx| {
        let decoded = task.await;
        cx.update(|cx| {
            if cx.global::<Pets>().generation != generation {
                return;
            }
            let sheet = match decoded {
                Ok((package, cells)) => Some(Arc::new(Sheet {
                    version: package.manifest.version,
                    package,
                    cells: cells
                        .into_iter()
                        .map(|(cell, buffer)| {
                            let image = RenderImage::new(vec![image::Frame::new(buffer)]);
                            (cell, Arc::new(image))
                        })
                        .collect(),
                })),
                Err(err) => {
                    eprintln!("gentle-shell-gpui: could not load the pet: {err}");
                    None
                }
            };
            cx.update_global::<Pets, _>(|p, _| {
                p.decoding = None;
                p.sheet = sheet;
            });
        });
    })
    .detach();
}

fn read_package_atlas(package: &PetPackage) -> Result<image::RgbaImage, String> {
    match &package.location {
        PetLocation::Builtin(files) => {
            read_atlas(image::ImageReader::new(Cursor::new(files.spritesheet)))
        }
        PetLocation::Imported(dir) | PetLocation::Codex(dir) => {
            let reader = image::ImageReader::open(dir.join(&package.manifest.spritesheet_path))
                .map_err(|error| error.to_string())?;
            read_atlas(reader)
        }
    }
}

fn read_atlas(
    reader: image::ImageReader<impl io::BufRead + io::Seek>,
) -> Result<image::RgbaImage, String> {
    Ok(reader
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?
        .into_rgba8())
}

const IDLE_CELL: Cell = Cell { column: 0, row: 0 };

fn thumbnail(package: &PetPackage) -> Option<Arc<RenderImage>> {
    // Decode only the resting frame, not every animation into the cache.
    let atlas = read_package_atlas(package).ok()?;
    let frame = cut_cell(&atlas, IDLE_CELL).ok()?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
}

/// The animation and look cells, cut from the atlas as BGRA (what
/// `RenderImage` expects). The atlas size was checked when the pet was found.
fn decode(
    atlas: &image::RgbaImage,
    version: SpriteVersion,
) -> Result<Vec<(Cell, image::RgbaImage)>, String> {
    let animations = STATES.map(|state| (state.row(), state.durations().len() as u32));
    let look = (SpriteVersion::V1.rows()..version.rows()).map(|row| (row, COLUMNS));
    animations
        .into_iter()
        .chain(look)
        .flat_map(|(row, columns)| (0..columns).map(move |column| Cell { column, row }))
        .map(|cell| Ok((cell, cut_cell(atlas, cell)?)))
        .collect()
}

fn cut_cell(atlas: &image::RgbaImage, cell: Cell) -> Result<image::RgbaImage, String> {
    let (x, y, w, h) = cell.rect();
    if x + w > atlas.width() || y + h > atlas.height() {
        return Err(format!(
            "the atlas has no cell {},{}",
            cell.column, cell.row
        ));
    }
    let mut buffer = image::imageops::crop_imm(atlas, x, y, w, h).to_image();
    for pixel in buffer.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{decode as decode_atlas, read_atlas};
    use std::path::Path;

    fn decode(
        path: &Path,
        version: SpriteVersion,
    ) -> Result<Vec<(Cell, image::RgbaImage)>, String> {
        decode_atlas(
            &read_atlas(image::ImageReader::open(path).unwrap())?,
            version,
        )
    }
    use gentle_core::pets::{COLUMNS, Cell, SpriteVersion};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "gentle-pets-{}-{:?}-{nonce}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn decode_cuts_every_animation_cell_as_bgra() {
        let dir = Scratch::new();
        let path = dir.0.join("sheet.png");
        let mut atlas = image::RgbaImage::new(1536, 2288);
        // The first idle cell's corner is red; the idle row's second cell blue.
        atlas.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        atlas.put_pixel(192, 0, image::Rgba([0, 0, 255, 128]));
        atlas.save(&path).unwrap();
        let cells = decode(&path, SpriteVersion::V2).unwrap();
        let cell = |column, row| {
            &cells
                .iter()
                .find(|(c, _)| *c == Cell { column, row })
                .unwrap()
                .1
        };
        assert_eq!(cell(0, 0).dimensions(), (192, 208));
        assert_eq!(cell(0, 0).get_pixel(0, 0).0, [0, 0, 255, 255]);
        assert_eq!(cell(1, 0).get_pixel(0, 0).0, [255, 0, 0, 128]);
    }

    #[test]
    fn decode_cuts_drag_rows_for_both_versions_and_look_rows_only_for_v2() {
        let dir = Scratch::new();
        let path = dir.0.join("sheet.png");
        for version in [SpriteVersion::V1, SpriteVersion::V2] {
            let (width, height) = version.atlas_size();
            image::RgbaImage::new(width, height).save(&path).unwrap();
            let cells = decode(&path, version).unwrap();
            for (row, count) in [
                (0, 6),
                (1, COLUMNS),
                (2, COLUMNS),
                (3, 0),
                (4, 5),
                (5, 8),
                (6, 6),
                (7, 6),
                (8, 6),
                (9, COLUMNS),
                (10, COLUMNS),
            ] {
                let columns: Vec<_> = cells
                    .iter()
                    .filter(|(cell, _)| cell.row == row)
                    .map(|(cell, _)| cell.column)
                    .collect();
                let count = if row < version.rows() { count } else { 0 };
                assert_eq!(
                    columns,
                    (0..count).collect::<Vec<_>>(),
                    "{version:?} row {row}"
                );
            }
        }
    }

    #[test]
    fn decode_rejects_a_sheet_too_small_for_the_animations() {
        let dir = Scratch::new();
        let path = dir.0.join("sheet.png");
        image::RgbaImage::new(192, 208).save(&path).unwrap();
        assert!(decode(&path, SpriteVersion::V1).is_err());
    }
}
