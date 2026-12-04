//! Pets: a Codex-compatible animated companion in the window's corner that
//! follows what the visible tab's agent is doing. The package format, its
//! validation and the timing rules are `gentle_core::pets`; this module keeps
//! the pets found, the chosen one's decoded frames and the settings
//! (Configuration → Appearance, `pets` in the app's `settings.json`).
//!
//! Pets come from two folders: `<app data dir>/pets/` (imported copies, the
//! app's own) and `${CODEX_HOME:-~/.codex}/pets/` (Codex's, only read).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gentle_core::pets::{self, COLUMNS, Cell, PetPackage, PetState, Settings, SpriteVersion};
use gpui_kit::*;

use crate::shared::{data_dir, themes};

#[cfg(any(target_os = "macos", windows))]
pub(super) mod desktop;
pub mod hatch;
mod overlay;

#[cfg(any(target_os = "macos", windows))]
pub(crate) use desktop::{close as close_desktop, is_window as is_desktop_window, window_closed};

pub use overlay::{PetOverlay, Turn};

/// Key of the app's `settings.json`.
const KEY: &str = "pets";

/// The animations the pet plays now; their cells are the ones decoded.
const STATES: [PetState; 7] = [
    PetState::Idle,
    PetState::RunningRight,
    PetState::RunningLeft,
    PetState::Running,
    PetState::Waiting,
    PetState::Failed,
    PetState::Review,
];

/// The chosen pet's frames, ready to paint.
pub struct Sheet {
    pub id: String,
    version: SpriteVersion,
    cells: HashMap<Cell, Arc<RenderImage>>,
}

impl Sheet {
    pub fn cell(&self, cell: Cell) -> Option<Arc<RenderImage>> {
        self.cells.get(&cell).cloned()
    }
}

pub struct Pets {
    settings: Settings,
    /// Every valid pet found, imported ones first in precedence.
    packages: Vec<PetPackage>,
    sheet: Option<Arc<Sheet>>,
    /// Bumped on every reload so a slow decode never replaces a newer one.
    generation: u64,
    /// The last import's failure, for Configuration to show.
    import_error: Option<String>,
    #[cfg(test)]
    test_store: Option<PathBuf>,
}

impl Global for Pets {}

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
    let settings = themes::store_path()
        .and_then(|path| themes::read_key(&path, KEY))
        .map(|value| Settings::from_json(&value))
        .unwrap_or_default();
    cx.set_global(Pets {
        settings,
        packages: Vec::new(),
        sheet: None,
        generation: 0,
        import_error: None,
        #[cfg(test)]
        test_store: None,
    });
    #[cfg(any(target_os = "macos", windows))]
    desktop::init(cx);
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
        dir: store.parent().unwrap().to_path_buf(),
        source: pets::PetSource::Imported,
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
        sheet: Some(Arc::new(Sheet {
            id: package.manifest.id.clone(),
            version,
            cells,
        })),
        packages: vec![package],
        generation: 0,
        import_error: None,
        test_store: Some(store),
    });
}

/// Pets are off when the app's setup didn't run (views built in tests).
static OFF: Settings = Settings {
    enabled: false,
    pet: None,
    size: pets::PetSize::Medium,
    position: None,
    place: pets::Place::Window,
    desktop_position: None,
};

pub fn settings(cx: &App) -> &Settings {
    cx.try_global::<Pets>().map_or(&OFF, |p| &p.settings)
}

pub fn desktop_placement(cx: &App) -> bool {
    cfg!(any(target_os = "macos", windows)) && settings(cx).place == pets::Place::Desktop
}

pub fn packages(cx: &App) -> &[PetPackage] {
    cx.try_global::<Pets>().map_or(&[], |p| &p.packages)
}

/// The pet on screen now, when one is on and decoded.
pub fn sheet(cx: &App) -> Option<Arc<Sheet>> {
    // Absent in tests that build a window without the app's setup.
    let pets = cx.try_global::<Pets>()?;
    pets.settings.enabled.then(|| pets.sheet.clone()).flatten()
}

pub fn import_error(cx: &App) -> Option<&str> {
    cx.try_global::<Pets>()?.import_error.as_deref()
}

/// Save new settings and load the pet they pick.
pub fn set(settings: Settings, cx: &mut App) {
    cx.update_global::<Pets, _>(|p, _| p.settings = settings.clone());
    load_sheet(cx);
    let path = themes::store_path;
    #[cfg(test)]
    let path = || cx.global::<Pets>().test_store.clone().or_else(path);
    if let Some(path) = path() {
        let value = settings.to_json();
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = themes::write_key(&path, KEY, value) {
                    eprintln!("gentle-shell-gpui: could not save the pet settings: {err}");
                }
            })
            .detach();
    }
}

/// Look for pets again, then load the chosen one.
pub fn rescan(cx: &mut App) {
    let imported = imported_dir();
    let codex = codex_dir();
    let task = cx.background_executor().spawn(async move {
        match imported {
            Some(imported) => pets::list_all(&imported, codex.as_deref()),
            None => codex
                .map(|codex| pets::list_packages(&codex, pets::PetSource::Codex))
                .unwrap_or_default(),
        }
    });
    cx.spawn(async move |cx| {
        let packages = task.await;
        cx.update(|cx| {
            cx.update_global::<Pets, _>(|p, _| p.packages = packages);
            load_sheet(cx);
        });
    })
    .detach();
}

/// Copy the pet in `folder` into the app's own pets, choose it and turn the
/// pet on. A folder that isn't a valid pet leaves everything as it was.
pub fn import(folder: PathBuf, cx: &mut App) {
    let Some(dest) = imported_dir() else {
        return;
    };
    let task = cx
        .background_executor()
        .spawn(async move { pets::import_package(&folder, &dest) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(package) => {
                cx.update_global::<Pets, _>(|p, _| p.import_error = None);
                let mut settings = settings(cx).clone();
                settings.enabled = true;
                settings.pet = Some(package.manifest.id);
                set(settings, cx);
                rescan(cx);
            }
            Err(err) => {
                cx.update_global::<Pets, _>(|p, _| p.import_error = Some(err.to_string()));
            }
        });
    })
    .detach();
}

/// Decode the chosen pet's frames in the background, unless they already are.
fn load_sheet(cx: &mut App) {
    let pets = cx.global::<Pets>();
    if !pets.settings.enabled {
        return;
    }
    let Some(package) = pets.settings.pick(&pets.packages).cloned() else {
        cx.update_global::<Pets, _>(|p, _| p.sheet = None);
        return;
    };
    if pets
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.id == package.manifest.id)
    {
        return;
    }
    let generation = cx.update_global::<Pets, _>(|p, _| {
        p.generation += 1;
        p.generation
    });
    let task = cx.background_executor().spawn(async move {
        decode(&package.spritesheet(), package.manifest.version).map(|cells| (package, cells))
    });
    cx.spawn(async move |cx| {
        let decoded = task.await;
        cx.update(|cx| {
            if cx.global::<Pets>().generation != generation {
                return;
            }
            let sheet = match decoded {
                Ok((package, cells)) => Some(Arc::new(Sheet {
                    id: package.manifest.id,
                    version: package.manifest.version,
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
            cx.update_global::<Pets, _>(|p, _| p.sheet = sheet);
        });
    })
    .detach();
}

/// The animation and look cells, cut from the atlas as BGRA (what
/// `RenderImage` expects). The atlas size was checked when the pet was found.
fn decode(path: &Path, version: SpriteVersion) -> Result<Vec<(Cell, image::RgbaImage)>, String> {
    let atlas = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let animations = STATES.map(|state| (state.row(), state.durations().len() as u32));
    let look = (SpriteVersion::V1.rows()..version.rows()).map(|row| (row, COLUMNS));
    animations
        .into_iter()
        .chain(look)
        .flat_map(|(row, columns)| (0..columns).map(move |column| Cell { column, row }))
        .map(|cell| {
            let (x, y, w, h) = cell.rect();
            if x + w > atlas.width() || y + h > atlas.height() {
                return Err(format!(
                    "the atlas has no cell {},{}",
                    cell.column, cell.row
                ));
            }
            let mut buffer = image::imageops::crop_imm(&atlas, x, y, w, h).to_image();
            for pixel in buffer.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Ok((cell, buffer))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::decode;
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
                (4, 0),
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
