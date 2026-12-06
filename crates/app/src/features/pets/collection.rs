//! The optional "Leasing TI" collection: companions downloaded on request from a
//! GitHub Release (one ZIP per companion) and installed as regular imports.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gentle_core::pet_archive;
use gpui_kit::*;

use super::{ImportNotice, Pets, imported_store, rescan, with_store};
use crate::shared::i18n::t;

/// The collection's name, shown on its button and notices.
pub(super) const NAME: &str = "Leasing TI";
pub(super) const TAG: &str = "pals-leasing-ti-v1";
/// Manifest IDs of the collection; each is published as `<id>.zip`.
pub(crate) const IDS: [&str; 14] = [
    "ada-chibi",
    "daniela-hornet",
    "edgardo-chibi",
    "fabiola-chibi",
    "gabriel-chibi",
    "jeanine-chibi",
    "juan-chibi",
    "lisha-chibi",
    "mario-chibi",
    "maryury-chibi",
    "nohelia-chibi",
    "osdy-chibi",
    "romario-chibi",
    "udaldo-chibi",
];
/// The archive importer's own size limit, enforced while downloading too.
const MIB: u64 = 1024 * 1024;
const MAX_ZIP: u64 = 40 * MIB;
/// Total size of the 14 ZIPs published in the release, rounded up.
pub(super) const DOWNLOAD_MB: u64 = 24;
const USER_AGENT: &str = concat!("gentle-shell-gpui/", env!("CARGO_PKG_VERSION"));

type Fetch = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// Replaces the network in tests.
#[cfg(test)]
pub(crate) struct TestFetch(pub Fetch);
#[cfg(test)]
impl Global for TestFetch {}

pub(crate) fn url(id: &str) -> String {
    format!("https://github.com/OsdyOrtiz/osdy-code-desktop/releases/download/{TAG}/{id}.zip")
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_ZIP)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

fn fetcher(_cx: &App) -> Fetch {
    #[cfg(test)]
    if let Some(fetch) = _cx.try_global::<TestFetch>() {
        return fetch.0.clone();
    }
    Arc::new(fetch)
}

pub(super) fn downloading(cx: &App) -> bool {
    cx.try_global::<Pets>().is_some_and(|pets| pets.downloading)
}

/// Download every companion of the collection and import it, then rescan once.
pub(super) fn download(cx: &mut App) {
    if !cx.has_global::<Pets>() || downloading(cx) {
        return;
    }
    let Some(dest) = imported_store(cx) else {
        cx.update_global::<Pets, _>(|p, _| {
            p.import_notice = Some(ImportNotice::Error(t("no app data folder").to_owned()));
        });
        return;
    };
    let fetch = fetcher(cx);
    cx.update_global::<Pets, _>(|p, _| {
        p.downloading = true;
        p.import_notice = None;
    });
    let task = cx
        .background_executor()
        .spawn(async move { install(&*fetch, &dest) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.update_global::<Pets, _>(|p, _| {
                p.downloading = false;
                p.import_notice = Some(result);
            });
            rescan(cx);
        });
    })
    .detach();
}

/// Install each companion independently: one failure doesn't stop the rest.
fn install(fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>, dest: &Path) -> ImportNotice {
    let mut installed = 0;
    let mut first_error = None;
    for id in IDS {
        // The network stays outside the store lock.
        match fetch(&url(id)).and_then(|bytes| import_zip(id, &bytes, dest)) {
            Ok(()) => installed += 1,
            Err(error) => {
                first_error.get_or_insert(format!("{id}: {error}"));
            }
        }
    }
    match first_error {
        None => ImportNotice::Collection(installed),
        Some(error) => ImportNotice::Error(
            t("{installed} of {total} {collection} companions were installed. {error}")
                .replace("{installed}", &installed.to_string())
                .replace("{total}", &IDS.len().to_string())
                .replace("{collection}", NAME)
                .replace("{error}", &error),
        ),
    }
}

fn import_zip(id: &str, bytes: &[u8], dest: &Path) -> Result<(), String> {
    // The guarded archive API refuses symlinked ancestors such as macOS's /var.
    let temp = std::env::temp_dir();
    let zip = temp.canonicalize().unwrap_or(temp).join(format!(
        "osdy-pal-{}-{}-{id}.zip",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    // A new file only: never write through something already at that path.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&zip)
        .and_then(|mut file| std::io::Write::write_all(&mut file, bytes))
        .map_err(|e| e.to_string())?;
    let result = with_store(|| {
        // Same resolution as the temporary ZIP: a data folder under a system
        // symlink (macOS's /var, e.g. an isolated `mktemp -d` data dir) is valid.
        std::fs::create_dir_all(dest)
            .and_then(|()| dest.canonicalize())
            .map_err(|error| pet_archive::PetArchiveError::Io {
                path: dest.to_path_buf(),
                error,
            })
            .and_then(|dest| pet_archive::import_archive(&zip, &dest))
    });
    let _ = std::fs::remove_file(&zip);
    result.map(|_| ()).map_err(|e| e.to_string())
}
