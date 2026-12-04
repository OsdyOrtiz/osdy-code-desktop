//! Import Stored or Deflated pet ZIPs and export Codex-compatible Stored ZIPs.

use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use zip::{
    CompressionMethod, ZipArchive, ZipReadOptions, ZipWriter, result::ZipError,
    write::SimpleFileOptions,
};

use crate::pets::{self, MANIFEST_FILE, PetError, PetLocation, PetManifest, PetPackage};

// Count every ZIP record, including explicit directories and OS metadata.
const MAX_ENTRIES: usize = 16;
// Match the folder import's manifest limit. The atlas can be lossless PNG or WebP.
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = MAX_ENTRY_BYTES + MAX_MANIFEST_BYTES;
// Bound the file itself before ZIP parses and indexes the central directory.
// Leave headroom for the headers, names and comments of 16 entries.
const MAX_ZIP_MIB: u64 = 40;
const MAX_ZIP_BYTES: u64 = MAX_ZIP_MIB * 1024 * 1024;
const EOCD_LEN: usize = 22;
const MAX_ZIP_COMMENT: usize = u16::MAX as usize;
const ZIP64_LOCATOR_LEN: usize = 20;
const LAYOUT: &str = "Put pet.json at the root or inside one folder in the ZIP.";

/// Why a pet ZIP could not be imported or exported.
#[derive(Debug)]
pub enum PetArchiveError {
    Pet(PetError),
    Zip(ZipError),
    Io { path: PathBuf, error: io::Error },
    Rejected(String),
}

impl fmt::Display for PetArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pet(error) => error.fmt(f),
            Self::Zip(error) => write!(f, "invalid pet ZIP: {error}"),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Rejected(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for PetArchiveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Pet(error) => Some(error),
            Self::Zip(error) => Some(error),
            Self::Io { error, .. } => Some(error),
            Self::Rejected(_) => None,
        }
    }
}

impl From<PetError> for PetArchiveError {
    fn from(error: PetError) -> Self {
        Self::Pet(error)
    }
}

impl From<ZipError> for PetArchiveError {
    fn from(error: ZipError) -> Self {
        Self::Zip(error)
    }
}

fn rejected(reason: impl Into<String>) -> PetArchiveError {
    PetArchiveError::Rejected(reason.into())
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> PetArchiveError + '_ {
    |error| PetArchiveError::Io {
        path: path.to_owned(),
        error,
    }
}

/// Write `<id>/pet.json` and the manifest's atlas, replacing `dest_zip` only
/// after the new ZIP is complete. Source and destination paths must not use
/// symlinks. As with folder import, their directories must not be changed
/// concurrently by an untrusted process.
pub fn export_package(package: &PetPackage, dest_zip: &Path) -> Result<(), PetArchiveError> {
    let dest_zip = absolute_path(dest_zip)?;
    check_destination(&dest_zip, false)?;
    let dir = match &package.location {
        PetLocation::Imported(dir) | PetLocation::Codex(dir) => dir,
        PetLocation::Builtin(files) => {
            let json = files.manifest.as_bytes();
            let manifest = manifest_from_bytes(json)?;
            let sheet_name = manifest_paths(&manifest)?;
            return export_files(&dest_zip, &manifest, &sheet_name, json, files.spritesheet);
        }
    };
    let manifest_path = absolute_path(&dir.join(MANIFEST_FILE))?;
    let mut json = Vec::new();
    let manifest_file = open_regular(&manifest_path)?;
    manifest_file
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut json)
        .map_err(io_at(&manifest_path))?;
    if json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(oversized(MANIFEST_FILE, MAX_MANIFEST_BYTES));
    }
    let manifest = manifest_from_bytes(&json)?;
    let sheet_name = manifest_paths(&manifest)?;
    let sheet_path = absolute_path(&dir.join(&manifest.spritesheet_path))?;
    let sheet = open_regular(&sheet_path)?;
    export_files(&dest_zip, &manifest, &sheet_name, &json, sheet)
}

fn export_files(
    dest_zip: &Path,
    manifest: &PetManifest,
    sheet_name: &str,
    json: &[u8],
    sheet: impl Read,
) -> Result<(), PetArchiveError> {
    if json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(oversized(MANIFEST_FILE, MAX_MANIFEST_BYTES));
    }
    let (temp, file) = Temporary::create(parent(dest_zip)?, "zipping", |path| {
        OpenOptions::new().write(true).create_new(true).open(path)
    })?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(format!("{}/{MANIFEST_FILE}", manifest.id), options)?;
    zip.write_all(json).map_err(io_at(dest_zip))?;
    zip.start_file(format!("{}/{sheet_name}", manifest.id), options)?;
    let bytes =
        io::copy(&mut sheet.take(MAX_ENTRY_BYTES + 1), &mut zip).map_err(io_at(dest_zip))?;
    if bytes > MAX_ENTRY_BYTES {
        return Err(oversized(sheet_name, MAX_ENTRY_BYTES));
    }
    let file = zip.finish()?;
    file.sync_all().map_err(io_at(dest_zip))?;
    drop(file);
    check_destination(dest_zip, false)?;
    fs::rename(&temp.path, dest_zip).map_err(io_at(dest_zip))
}

/// Import a single pet from a Stored or Deflated ZIP, with `pet.json` at the root
/// or under one enclosing folder. OS metadata does not affect the layout.
/// All entries are checked (including size and CRC), but only the manifest
/// and spritesheet are extracted. Uses the existing folder importer to
/// validate the atlas and replace a pet with the same ID.
/// The application must own `dest_root` and serialize writes to its pet store.
pub fn import_archive(zip: &Path, dest_root: &Path) -> Result<PetPackage, PetArchiveError> {
    let zip = absolute_path(zip)?;
    let mut file = open_regular(&zip)?;
    let length = file.metadata().map_err(io_at(&zip))?.len();
    if length > MAX_ZIP_BYTES {
        return Err(rejected(format!("pet ZIP file exceeds {MAX_ZIP_MIB} MiB")));
    }
    check_directory_record(&mut file, length, &zip)?;
    let mut archive = ZipArchive::new(file)?;
    let (entries, manifest_index) = archive_entries(&archive)?;
    let mut total = 0;
    let mut json = Vec::new();
    let manifest_name = &entries[manifest_index].name;
    copy_entry(
        &mut archive,
        manifest_index,
        manifest_name,
        MAX_MANIFEST_BYTES,
        &mut total,
        &mut json,
        &zip,
    )?;
    let manifest = manifest_from_bytes(&json)?;
    let sheet_name = manifest_paths(&manifest)?;
    let sheet_entry = match manifest_name.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{sheet_name}"),
        None => sheet_name,
    };
    let sheet_index = entries
        .iter()
        .position(|entry| !entry.directory && !entry.os_metadata && entry.name == sheet_entry)
        .filter(|&index| index != manifest_index)
        .ok_or_else(|| PetError::Spritesheet(format!("missing {sheet_entry:?} in the ZIP")))?;

    let root = absolute_path(dest_root)?;
    if check_destination(&root, true)?.is_none() {
        match fs::create_dir(&root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                check_destination(&root, true)?;
            }
            Err(error) => return Err(io_at(&root)(error)),
        }
    }
    check_destination(&root.join(&manifest.id), true)?;
    let (temp, ()) = Temporary::create(&root, "unzipping", |path| {
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(path)
    })?;
    let sheet_path = temp.path.join(&manifest.spritesheet_path);
    let sheet_parent = parent(&sheet_path)?;
    fs::create_dir_all(sheet_parent).map_err(io_at(sheet_parent))?;
    let manifest_path = temp.path.join(MANIFEST_FILE);
    File::create_new(&manifest_path)
        .and_then(|mut file| file.write_all(&json))
        .map_err(io_at(&manifest_path))?;
    let mut sheet = File::create_new(&sheet_path).map_err(io_at(&sheet_path))?;
    for (index, entry) in entries.iter().enumerate() {
        if index == manifest_index {
            continue;
        }
        let (output, path): (&mut dyn Write, &Path) = if index == sheet_index {
            (&mut sheet, &sheet_path)
        } else {
            (&mut io::sink(), &zip)
        };
        let cap = if entry.directory { 0 } else { MAX_ENTRY_BYTES };
        copy_entry(
            &mut archive,
            index,
            &entry.name,
            cap,
            &mut total,
            output,
            path,
        )?;
    }
    drop(sheet);
    Ok(pets::import_package(&temp.path, &root)?)
}

fn check_directory_record(
    file: &mut File,
    length: u64,
    path: &Path,
) -> Result<(), PetArchiveError> {
    // ZIP's reader indexes the central directory at construction. Bound the
    // work first, using the end record and its declared comment length.
    let search_offset = length.saturating_sub((EOCD_LEN + MAX_ZIP_COMMENT) as u64);
    let read_offset = search_offset.saturating_sub(ZIP64_LOCATOR_LEN as u64);
    let search_start = (search_offset - read_offset) as usize;
    let mut tail = vec![0; (length - read_offset) as usize];
    file.seek(SeekFrom::Start(read_offset))
        .map_err(io_at(path))?;
    file.read_exact(&mut tail).map_err(io_at(path))?;
    let word =
        |record: &[u8], offset| u16::from_le_bytes(record[offset..offset + 2].try_into().unwrap());
    let mut records = tail
        .windows(EOCD_LEN)
        .enumerate()
        .skip(search_start)
        .rev()
        .filter(|&(i, record)| {
            record.starts_with(b"PK\x05\x06")
                && i + EOCD_LEN + usize::from(word(record, 20)) == tail.len()
        });
    let (i, record) = records
        .next()
        .ok_or_else(|| rejected("invalid pet ZIP: missing end of central directory"))?;
    if records.next().is_some() {
        return Err(rejected(
            "invalid pet ZIP: ambiguous end of central directory",
        ));
    }
    let dword = |offset| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
    let disk = word(record, 4);
    let start_disk = word(record, 6);
    let disk_entries = word(record, 8);
    let entries = word(record, 10);
    let size = dword(12);
    let offset = dword(16);
    let zip64_locator = i
        .checked_sub(ZIP64_LOCATOR_LEN)
        .is_some_and(|start| tail[start..].starts_with(b"PK\x06\x07"));
    if [disk, start_disk, disk_entries, entries].contains(&u16::MAX)
        || size == u32::MAX
        || offset == u32::MAX
        || zip64_locator
    {
        return Err(rejected("pet ZIP uses ZIP64, which is not supported"));
    }
    if usize::from(entries) > MAX_ENTRIES {
        return Err(too_many_entries());
    }
    if disk != 0 || start_disk != 0 || disk_entries != entries {
        return Err(rejected(
            "invalid pet ZIP: inconsistent disk or entry counts",
        ));
    }
    if u64::from(offset) + u64::from(size) != read_offset + i as u64 {
        return Err(rejected(
            "invalid pet ZIP: inconsistent central directory bounds",
        ));
    }
    Ok(())
}

fn too_many_entries() -> PetArchiveError {
    rejected(format!("pet ZIP has more than {MAX_ENTRIES} entries"))
}

struct Entry {
    name: String,
    directory: bool,
    os_metadata: bool,
}

fn is_os_metadata(name: &str, directory: bool) -> bool {
    let basename = name.rsplit('/').next().unwrap_or(name);
    name.starts_with("__MACOSX/")
        || (!directory
            && (basename.starts_with("._")
                || matches!(basename, ".DS_Store" | "Thumbs.db" | "desktop.ini")))
}

fn archive_entries(archive: &ZipArchive<File>) -> Result<(Vec<Entry>, usize), PetArchiveError> {
    if archive.len() > MAX_ENTRIES {
        return Err(too_many_entries());
    }
    if archive.has_duplicate_names() {
        return Err(rejected("pet ZIP contains duplicate entry names"));
    }
    let mut manifest = None;
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index_data(index)?;
        let name = entry.name()?.into_owned();
        let directory = entry.is_dir();
        let strip_directory_suffix = |name: &str| directory && name.ends_with('/');
        let raw = String::from_utf8_lossy(entry.name_raw());
        for name in [&*name, &*raw] {
            let path = if strip_directory_suffix(name) {
                &name[..name.len() - 1]
            } else {
                name
            };
            if !safe_zip_name(path) {
                return Err(rejected(format!("unsafe ZIP entry name: {name:?}")));
            }
        }
        if entry.is_symlink() {
            return Err(rejected(format!(
                "ZIP entry {name:?} is a symbolic link; repackage it as a regular file"
            )));
        }
        if !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(rejected(format!(
                "ZIP entry {name:?}: only Stored and Deflated entries are supported"
            )));
        }
        // Metadata still goes through the same guards and copy_entry byte/CRC checks.
        let os_metadata = is_os_metadata(&name, directory);
        if !directory
            && !os_metadata
            && (name == MANIFEST_FILE
                || name
                    .split_once('/')
                    .is_some_and(|(_, rest)| rest == MANIFEST_FILE))
            && manifest.replace(index).is_some()
        {
            return Err(rejected(LAYOUT));
        }
        entries.push(Entry {
            name,
            directory,
            os_metadata,
        });
    }
    let manifest = manifest.ok_or_else(|| rejected(LAYOUT))?;
    if let Some((folder, _)) = entries[manifest].name.split_once('/')
        && entries
            .iter()
            .filter(|entry| !entry.os_metadata)
            .any(|entry| {
                // An explicit directory record (e.g. `bundle/`) shares the
                // same enclosing folder as its contents.
                entry.name.split_once('/').map(|(parent, _)| parent) != Some(folder)
            })
    {
        return Err(rejected(LAYOUT));
    }
    Ok((entries, manifest))
}

fn oversized(name: &str, cap: u64) -> PetArchiveError {
    rejected(format!("ZIP entry {name:?} exceeds {cap} bytes"))
}

fn copy_entry(
    archive: &mut ZipArchive<File>,
    index: usize,
    name: &str,
    cap: u64,
    total: &mut u64,
    output: &mut dyn Write,
    output_path: &Path,
) -> Result<(), PetArchiveError> {
    let options = ZipReadOptions::new().enforce_header_consistency(true);
    let mut reader = archive.by_index_with_options(index, options)?;
    let remaining = MAX_TOTAL_BYTES - *total;
    // Read one byte past the smaller budget to distinguish EOF from an
    // oversized entry, and read to EOF on success so ZIP verifies the CRC.
    let mut size = 0;
    let mut buffer = [0; 8192];
    loop {
        let limit = (cap.min(remaining) - size + 1).min(buffer.len() as u64) as usize;
        let n = reader.read(&mut buffer[..limit]).map_err(ZipError::Io)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > cap {
            return Err(oversized(name, cap));
        }
        if size > remaining {
            return Err(rejected(format!(
                "pet ZIP total uncompressed size exceeds {MAX_TOTAL_BYTES} bytes"
            )));
        }
        output.write_all(&buffer[..n]).map_err(io_at(output_path))?;
    }
    if size != reader.size() {
        return Err(rejected(format!(
            "invalid pet ZIP: wrong declared size for {name:?}"
        )));
    }
    *total += size;
    Ok(())
}

fn manifest_from_bytes(bytes: &[u8]) -> Result<PetManifest, PetArchiveError> {
    let text = std::str::from_utf8(bytes).map_err(|error| PetError::Manifest(error.to_string()))?;
    Ok(pets::parse_manifest(text)?)
}

fn manifest_paths(manifest: &PetManifest) -> Result<String, PetError> {
    if !safe_zip_name(&manifest.id) {
        return Err(PetError::InvalidId(manifest.id.clone()));
    }
    let path = &manifest.spritesheet_path;
    let unsafe_path = || PetError::UnsafePath(path.display().to_string());
    let names = path
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str().ok_or_else(unsafe_path),
            _ => Err(unsafe_path()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let name = names.join("/");
    if !safe_zip_name(&name) {
        return Err(unsafe_path());
    }
    Ok(name)
}

fn safe_zip_name(name: &str) -> bool {
    // Apply Windows path rules everywhere so an archive exported on Unix is
    // also safe on Windows (drive prefixes, alternate streams and devices).
    name.split('/').all(|part| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
            && !part.chars().any(char::is_control)
            && !windows_device_name(part)
    })
}

fn windows_device_name(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn absolute_path(path: &Path) -> Result<PathBuf, PetArchiveError> {
    // Strip trailing separators so symlink_metadata inspects the link itself.
    Ok(std::path::absolute(path)
        .map_err(io_at(path))?
        .components()
        .collect())
}

fn parent(path: &Path) -> Result<&Path, PetArchiveError> {
    path.parent()
        .ok_or_else(|| rejected(format!("{} has no parent folder", path.display())))
}

fn metadata_no_links(path: &Path) -> Result<Option<Metadata>, PetArchiveError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_at(path)(error)),
    };
    #[cfg(windows)]
    let reparse_point = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x0400 != 0
    };
    #[cfg(not(windows))]
    let reparse_point = false;
    if metadata.is_symlink() || reparse_point {
        return Err(rejected(format!(
            "{} is a symbolic link or junction; choose a regular path",
            path.display()
        )));
    }
    Ok(Some(metadata))
}

fn check_destination(path: &Path, directory: bool) -> Result<Option<Metadata>, PetArchiveError> {
    let parents: Vec<_> = path.ancestors().skip(1).collect();
    for part in parents.into_iter().rev() {
        if !metadata_no_links(part)?.is_some_and(|metadata| metadata.is_dir()) {
            return Err(rejected(format!(
                "{} is not an existing folder",
                part.display()
            )));
        }
    }
    let metadata = metadata_no_links(path)?;
    if metadata.as_ref().is_some_and(|meta| {
        if directory {
            !meta.is_dir()
        } else {
            !meta.is_file()
        }
    }) {
        let expected = if directory { "folder" } else { "regular file" };
        return Err(rejected(format!("{} is not a {expected}", path.display())));
    }
    Ok(metadata)
}

fn open_regular(path: &Path) -> Result<File, PetArchiveError> {
    if check_destination(path, false)?.is_none() {
        return Err(io_at(path)(io::ErrorKind::NotFound.into()));
    }
    File::open(path).map_err(io_at(path))
}

struct Temporary {
    path: PathBuf,
    directory: bool,
}

impl Temporary {
    fn create<T>(
        root: &Path,
        suffix: &str,
        create: impl Fn(&Path) -> io::Result<T>,
    ) -> Result<(Self, T), PetArchiveError> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        for _ in 0..MAX_ENTRIES {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!(".pet-{}-{seq}.{suffix}", std::process::id()));
            match create(&path) {
                Ok(handle) => {
                    return Ok((
                        Self {
                            path,
                            directory: suffix == "unzipping",
                        },
                        handle,
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_at(&path)(error)),
            }
        }
        Err(rejected(format!(
            "could not create a temporary pet path in {}",
            root.display()
        )))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if self.directory {
            let _ = fs::remove_dir_all(&self.path);
        } else {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::{MANIFEST_FILE, PetSource, SpriteVersion, load_package};
    use std::fs;
    use std::io::{Cursor, Write};
    use std::path::PathBuf;
    use std::sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    };
    use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

    const SHEET: &str = "art/sheet.png";
    const MIB: usize = 1024 * 1024;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn scratch() -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "gentle-pet-archive-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }

    fn manifest(name: &str) -> String {
        serde_json::json!({
            "id": "moth", "displayName": name, "description": "It likes lamps",
            "spriteVersionNumber": 2, "spritesheetPath": SHEET,
        })
        .to_string()
    }

    fn png((w, h): (u32, u32)) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        image::GrayImage::new(w, h)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    fn sheet() -> &'static [u8] {
        static SHEET: OnceLock<Vec<u8>> = OnceLock::new();
        SHEET.get_or_init(|| png(SpriteVersion::V2.atlas_size()))
    }

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        archive_with_method(entries, CompressionMethod::Stored)
    }

    fn archive_with_method(entries: &[(&str, &[u8])], method: CompressionMethod) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(method);
        for &(name, bytes) in entries {
            if name.ends_with('/') {
                zip.add_directory(name, options).unwrap();
            } else {
                zip.start_file(name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    fn paths(root: &Path) -> Vec<String> {
        let mut paths = fs::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        paths.sort();
        paths
    }

    fn setup() -> (Scratch, PathBuf, PathBuf) {
        let temp = scratch();
        let zip = temp.0.join("pet.zip");
        let dest = temp.0.join("pets");
        fs::create_dir(&dest).unwrap();
        (temp, zip, dest)
    }

    fn rejected(bytes: &[u8], message: &str) -> PetArchiveError {
        let (temp, zip, dest) = setup();
        fs::write(&zip, bytes).unwrap();
        fs::create_dir(dest.join("existing")).unwrap();
        fs::write(dest.join("existing/marker"), b"unchanged").unwrap();
        let error = import_archive(&zip, &dest).unwrap_err();
        assert_eq!(paths(&dest), ["existing"]);
        assert_eq!(paths(&temp.0), ["pet.zip", "pets"]);
        assert_eq!(
            fs::read(dest.join("existing/marker")).unwrap(),
            b"unchanged"
        );
        assert!(error.to_string().contains(message), "{error}");
        error
    }

    fn assert_installed(pet: &PetPackage, dest: &Path, name: &str) {
        assert_eq!(pet.source(), PetSource::Imported);
        assert_eq!(pet.dir().unwrap(), dest.join("moth"));
        assert_eq!(pet.manifest.display_name, name);
        assert_eq!(pet.manifest.version, SpriteVersion::V2);
        assert_eq!(
            fs::read(pet.dir().unwrap().join(MANIFEST_FILE)).unwrap(),
            manifest(name).as_bytes()
        );
        assert_eq!(fs::read(pet.spritesheet().unwrap()).unwrap(), sheet());
        assert_eq!(paths(dest), ["moth"]);
        assert_eq!(paths(pet.dir().unwrap()), ["art", "pet.json"]);
    }

    fn make_source(root: &Path) -> PetPackage {
        let source = root.join("source");
        fs::create_dir_all(source.join("art")).unwrap();
        fs::write(source.join(MANIFEST_FILE), manifest("Moth")).unwrap();
        fs::write(source.join(SHEET), sheet()).unwrap();
        load_package(&source, PetSource::Codex).unwrap()
    }

    #[test]
    fn export_round_trips_as_a_codex_folder() {
        let (temp, zip, dest) = setup();
        let source = make_source(&temp.0);
        fs::write(&zip, b"previous archive").unwrap();
        export_package(&source, &zip).unwrap();
        assert_eq!(paths(&temp.0), ["pet.zip", "pets", "source"]);
        let archive = ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
        assert_eq!(
            archive.file_names().map(Result::unwrap).collect::<Vec<_>>(),
            ["moth/pet.json", "moth/art/sheet.png"]
        );
        for i in 0..archive.len() {
            assert_eq!(
                archive.by_index_data(i).unwrap().compression(),
                CompressionMethod::Stored
            );
        }
        assert_installed(&import_archive(&zip, &dest).unwrap(), &dest, "Moth");
    }

    #[test]
    fn imports_a_root_manifest() {
        let (_temp, zip, dest) = setup();
        fs::write(
            &zip,
            archive(&[
                (SHEET, sheet()),
                (MANIFEST_FILE, manifest("Moth").as_bytes()),
            ]),
        )
        .unwrap();
        assert_installed(&import_archive(&zip, &dest).unwrap(), &dest, "Moth");
    }

    #[test]
    fn imports_a_single_top_level_folder_and_ignores_extras() {
        let (_temp, zip, dest) = setup();
        fs::write(
            &zip,
            archive(&[
                ("bundle/", b""),
                ("bundle/art/", b""),
                ("bundle/pet.json", manifest("Moth").as_bytes()),
                ("bundle/art/sheet.png", sheet()),
                ("bundle/readme.txt", b"not installed"),
            ]),
        )
        .unwrap();
        assert_installed(&import_archive(&zip, &dest).unwrap(), &dest, "Moth");
    }

    #[test]
    fn imports_a_finder_zip_with_nested_art_and_ignores_os_metadata() {
        let (_temp, zip, dest) = setup();
        fs::write(
            &zip,
            archive_with_method(
                &[
                    ("bundle/", b""),
                    ("bundle/art/", b""),
                    ("bundle/art/sheet.png", sheet()),
                    ("__MACOSX/", b""),
                    ("__MACOSX/bundle/", b""),
                    ("__MACOSX/bundle/art/", b""),
                    ("__MACOSX/bundle/art/._sheet.png", b"resource fork"),
                    ("bundle/pet.json", manifest("Moth").as_bytes()),
                    ("__MACOSX/bundle/._pet.json", b"resource fork"),
                    ("__MACOSX/pet.json", b"not a manifest"),
                    ("._bundle", b"resource fork"),
                    ("bundle/art/._sheet.png", b"resource fork"),
                    (".DS_Store", b"metadata"),
                    ("Thumbs.db", b"metadata"),
                    ("desktop.ini", b"metadata"),
                ],
                CompressionMethod::Deflated,
            ),
        )
        .unwrap();
        let pet = import_archive(&zip, &dest).unwrap();
        assert_installed(&pet, &dest, "Moth");
        assert_eq!(paths(&pet.dir().unwrap().join("art")), ["sheet.png"]);
    }

    #[test]
    fn metadata_cannot_supply_a_spritesheet() {
        let json = manifest("Moth").replace(SHEET, "art/._sheet.png");
        let error = rejected(
            &archive(&[
                (MANIFEST_FILE, json.as_bytes()),
                ("art/._sheet.png", sheet()),
            ]),
            "missing",
        );
        assert_eq!(
            error.to_string(),
            "unreadable spritesheet: missing \"art/._sheet.png\" in the ZIP"
        );
    }

    #[test]
    fn rejects_other_archive_layouts() {
        let json = manifest("Moth");
        for entries in [
            vec![("readme", b"no manifest".as_slice())],
            vec![("double/nested/pet.json", json.as_bytes())],
            vec![
                ("one/pet.json", json.as_bytes()),
                ("two/pet.json", json.as_bytes()),
            ],
            vec![
                ("one/pet.json", json.as_bytes()),
                ("one/art/sheet.png", sheet()),
                ("two/readme", b"extra"),
            ],
        ] {
            let message = rejected(&archive(&entries), "pet.json").to_string();
            assert_eq!(
                message,
                "Put pet.json at the root or inside one folder in the ZIP."
            );
            assert_eq!(
                crate::i18n::tr(crate::i18n::Language::Spanish, &message),
                "Pon pet.json en la raíz o dentro de una sola carpeta del ZIP."
            );
        }
    }

    fn unsafe_name(name: &str) {
        rejected(
            &archive(&[
                (MANIFEST_FILE, manifest("Moth").as_bytes()),
                (SHEET, sheet()),
                (name, b"unsafe"),
            ]),
            "unsafe ZIP entry name",
        );
    }

    #[test]
    fn rejects_absolute_entry_names() {
        unsafe_name("/escaped");
    }

    #[test]
    fn rejects_parent_traversal_entry_names() {
        unsafe_name("art/../escaped");
    }

    #[test]
    fn rejects_backslashes_in_entry_names() {
        unsafe_name(r"art\escaped");
    }

    #[test]
    fn rejects_drive_prefixes_in_entry_names() {
        unsafe_name("C:escaped");
    }

    #[test]
    fn rejects_symlink_entries_even_if_unused() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(MANIFEST_FILE, options).unwrap();
        zip.write_all(manifest("Moth").as_bytes()).unwrap();
        zip.start_file(SHEET, options).unwrap();
        zip.write_all(sheet()).unwrap();
        zip.add_symlink("ignored", "../outside", options).unwrap();
        rejected(&zip.finish().unwrap().into_inner(), "symbolic link");
    }

    #[test]
    fn rejects_too_many_entries_before_parsing_the_directory() {
        let json = manifest("Moth");
        let names = (0..15).map(|i| format!("._extra{i}")).collect::<Vec<_>>();
        let mut entries = vec![(MANIFEST_FILE, json.as_bytes()), (SHEET, sheet())];
        entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
        rejected(&archive(&entries), "more than 16 entries");
        for count in [17_u16, u16::MAX] {
            // A count cannot be trusted as actual records exist. Reject the
            // oversized declaration before ZIP can try to parse any records.
            let mut bytes = archive(&[("tiny", b"")]);
            let eocd = bytes.len() - 22;
            bytes[eocd + 8..eocd + 10].copy_from_slice(&count.to_le_bytes());
            bytes[eocd + 10..eocd + 12].copy_from_slice(&count.to_le_bytes());
            let message = if count == u16::MAX {
                "ZIP64"
            } else {
                "more than 16 entries"
            };
            rejected(&bytes, message);
        }
    }

    #[test]
    fn deflated_imports_use_actual_uncompressed_size_limits() {
        let (_temp, zip, dest) = setup();
        let json = manifest("Moth");
        let oversized = vec![0; 32 * MIB + 1];
        let compressed = archive_with_method(
            &[(MANIFEST_FILE, json.as_bytes()), (SHEET, &oversized)],
            CompressionMethod::Deflated,
        );
        assert!(compressed.len() < MIB);
        rejected(&compressed, "art/sheet.png\" exceeds 33554432 bytes");

        fs::write(
            &zip,
            archive_with_method(
                &[(MANIFEST_FILE, json.as_bytes()), (SHEET, sheet())],
                CompressionMethod::Deflated,
            ),
        )
        .unwrap();
        assert_installed(&import_archive(&zip, &dest).unwrap(), &dest, "Moth");
    }

    #[test]
    fn rejects_compression_other_than_stored_or_deflated() {
        let mut bytes = archive(&[(MANIFEST_FILE, manifest("Moth").as_bytes())]);
        // Mark the entry as Bzip2, which the pet format does not accept.
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[8] = 12;
        bytes[central + 10] = 12;
        rejected(&bytes, "only Stored and Deflated entries are supported");
    }

    #[test]
    fn rejects_oversized_manifest() {
        let mut json = manifest("Moth").into_bytes();
        json.resize(64 * 1024 + 1, b' ');
        let mut bytes = archive(&[(MANIFEST_FILE, &json), (SHEET, sheet())]);
        rejected(&bytes, "pet.json\" exceeds 65536 bytes");
        // Both headers underreport the uncompressed size. The ZIP reader
        // must still reject the entry when it reads past that declaration.
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[22..26].copy_from_slice(&1_u32.to_le_bytes());
        bytes[central + 24..central + 28].copy_from_slice(&1_u32.to_le_bytes());
        rejected(&bytes, "invalid pet ZIP");
    }

    #[test]
    fn rejects_oversized_spritesheet() {
        let mut resized = sheet().to_vec();
        resized.resize(32 * MIB + 1, 0);
        rejected(
            &archive(&[
                (MANIFEST_FILE, manifest("Moth").as_bytes()),
                (SHEET, &resized),
            ]),
            "art/sheet.png\" exceeds 33554432 bytes",
        );
    }

    #[test]
    fn rejects_oversized_total_including_ignored_entries() {
        let extra = vec![0; 17 * MIB];
        for (a, b) in [("a", "b"), ("__MACOSX/._pet.json", "art/._sheet.png")] {
            rejected(
                &archive(&[
                    (MANIFEST_FILE, manifest("Moth").as_bytes()),
                    (SHEET, sheet()),
                    (a, &extra),
                    (b, &extra),
                ]),
                "total uncompressed size",
            );
        }
    }

    #[test]
    fn rejects_an_oversized_zip_before_loading_its_directory() {
        let bytes = vec![0; 40 * MIB + 1];
        rejected(&bytes, "ZIP file exceeds 40 MiB");
    }

    #[test]
    fn rejects_malformed_zip() {
        rejected(b"not a ZIP", "invalid pet ZIP");
    }

    #[test]
    fn rejects_corrupt_entry_data_even_if_unused() {
        let mut bytes = archive(&[
            (MANIFEST_FILE, manifest("Moth").as_bytes()),
            (SHEET, sheet()),
            ("readme", b"unique-extra-content"),
        ]);
        let i = bytes
            .windows(20)
            .position(|w| w == b"unique-extra-content")
            .unwrap();
        bytes[i] = b'!';
        rejected(&bytes, "invalid pet ZIP");
    }

    #[test]
    fn wraps_pet_validation_errors() {
        let error = rejected(
            &archive(&[
                (MANIFEST_FILE, manifest("Moth").as_bytes()),
                (SHEET, &png((10, 10))),
            ]),
            "spritesheet is 10x10, expected 1536x2288",
        );
        assert!(matches!(
            error,
            PetArchiveError::Pet(PetError::Dimensions {
                expected: (1536, 2288),
                found: (10, 10)
            })
        ));
    }

    #[test]
    fn rejects_unsafe_manifest_spritesheet_path() {
        let json = manifest("Moth").replace(SHEET, "../escaped.png");
        let error = rejected(
            &archive(&[(MANIFEST_FILE, json.as_bytes()), (SHEET, sheet())]),
            "spritesheetPath leaves the pet folder",
        );
        assert!(matches!(
            error,
            PetArchiveError::Pet(PetError::UnsafePath(_))
        ));
    }

    #[test]
    fn reimport_replaces_only_the_same_id() {
        let (_temp, zip, dest) = setup();
        for name in ["Original", "Updated"] {
            fs::write(
                &zip,
                archive(&[(MANIFEST_FILE, manifest(name).as_bytes()), (SHEET, sheet())]),
            )
            .unwrap();
            assert_installed(&import_archive(&zip, &dest).unwrap(), &dest, name);
        }
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_read_only_pet_leaves_no_incomplete_import() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let mut staging_leftovers = Vec::new();
        for from_zip in [false, true] {
            let (temp, zip, dest) = setup();
            if fs::metadata(&dest).unwrap().uid() == 0 {
                return;
            }
            let source = temp.0.join("source");
            fs::create_dir(&source).unwrap();
            let flat = "sheet.png";
            let old = manifest("Original").replace(SHEET, flat);
            fs::write(source.join(MANIFEST_FILE), &old).unwrap();
            fs::write(source.join(flat), sheet()).unwrap();
            let installed = pets::import_package(&source, &dest).unwrap();
            fs::set_permissions(installed.dir().unwrap(), fs::Permissions::from_mode(0o500))
                .unwrap();

            let new = manifest("Updated")
                .replace(SHEET, flat)
                .replace("\"spriteVersionNumber\":2", "\"spriteVersionNumber\":1");
            let new_sheet = png(SpriteVersion::V1.atlas_size());
            let result = if from_zip {
                fs::write(
                    &zip,
                    archive(&[(MANIFEST_FILE, new.as_bytes()), (flat, &new_sheet)]),
                )
                .unwrap();
                import_archive(&zip, &dest)
            } else {
                fs::write(source.join(MANIFEST_FILE), &new).unwrap();
                fs::write(source.join(flat), &new_sheet).unwrap();
                pets::import_package(&source, &dest).map_err(PetArchiveError::from)
            };

            for name in paths(&dest) {
                let dir = dest.join(&name);
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
                for entry in fs::read_dir(&dir).unwrap() {
                    let entry = entry.unwrap();
                    if entry.file_type().unwrap().is_dir() {
                        fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o700))
                            .unwrap();
                    }
                }
                if name.starts_with(".moth") && name.ends_with(".importing") {
                    staging_leftovers.push((from_zip, name));
                }
            }
            let (expected_json, expected_sheet) = match result {
                Ok(package) => {
                    assert_eq!(package.dir().unwrap(), installed.dir().unwrap());
                    (new, new_sheet.as_slice())
                }
                Err(_) => (old, sheet()),
            };
            assert_eq!(
                fs::read(installed.dir().unwrap().join(MANIFEST_FILE)).unwrap(),
                expected_json.as_bytes()
            );
            assert_eq!(
                fs::read(installed.spritesheet().unwrap()).unwrap(),
                expected_sheet
            );
        }
        assert!(
            staging_leftovers.is_empty(),
            "leftover staging directories (from_zip, name): {staging_leftovers:?}"
        );
    }

    #[test]
    fn export_failure_after_starting_the_zip_preserves_existing_output() {
        let (temp, zip, _dest) = setup();
        let source = make_source(&temp.0);
        fs::write(&zip, b"previous archive").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(source.spritesheet().unwrap())
            .unwrap()
            .set_len(32 * MIB as u64 + 1)
            .unwrap();
        assert!(
            export_package(&source, &zip)
                .unwrap_err()
                .to_string()
                .contains("art/sheet.png\" exceeds 33554432 bytes")
        );
        assert_eq!(fs::read(&zip).unwrap(), b"previous archive");
        assert_eq!(paths(&temp.0), ["pet.zip", "pets", "source"]);
    }

    #[cfg(unix)]
    #[test]
    fn export_rejects_symlinks_and_preserves_existing_output() {
        use std::os::unix::fs::symlink;
        let (temp, zip, _dest) = setup();
        let source = make_source(&temp.0);
        let outside = temp.0.join("outside");
        fs::write(&outside, b"untouched").unwrap();
        symlink(&outside, &zip).unwrap();
        assert!(
            export_package(&source, &zip)
                .unwrap_err()
                .to_string()
                .contains("symbolic link")
        );
        assert!(fs::symlink_metadata(&zip).unwrap().is_symlink());
        assert_eq!(fs::read(&outside).unwrap(), b"untouched");
        fs::remove_file(&zip).unwrap();
        fs::write(&zip, b"previous archive").unwrap();
        fs::rename(source.dir().unwrap().join("art"), temp.0.join("art")).unwrap();
        symlink(temp.0.join("art"), source.dir().unwrap().join("art")).unwrap();
        assert!(
            export_package(&source, &zip)
                .unwrap_err()
                .to_string()
                .contains("symbolic link")
        );
        assert_eq!(fs::read(&zip).unwrap(), b"previous archive");
        assert_eq!(
            paths(&temp.0),
            ["art", "outside", "pet.zip", "pets", "source"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn import_rejects_symlinked_destinations() {
        use std::os::unix::fs::symlink;
        let (temp, zip, dest) = setup();
        let outside = temp.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(
            &zip,
            archive(&[
                (MANIFEST_FILE, manifest("Moth").as_bytes()),
                (SHEET, sheet()),
            ]),
        )
        .unwrap();
        symlink(&outside, temp.0.join("linked")).unwrap();
        symlink(&outside, dest.join("moth")).unwrap();
        for root in [temp.0.join("linked"), dest.clone()] {
            assert!(
                import_archive(&zip, &root)
                    .unwrap_err()
                    .to_string()
                    .contains("symbolic link")
            );
            assert!(paths(&outside).is_empty());
            assert_eq!(paths(&dest), ["moth"]);
            assert!(
                fs::symlink_metadata(dest.join("moth"))
                    .unwrap()
                    .is_symlink()
            );
        }
    }
}
