//! `transcript_image`'s bytes (docs/remote-protocol.md, Images): the
//! conversation's images as Pi keeps them (base64), and assistant Markdown
//! images from a `data:` URI or a file inside the agent's folder. Reading a
//! file is blocking I/O: call off the UI thread.

use std::io::Read as _;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gentle_core::remote::images::{MAX_MARKDOWN_BYTES, Src, markdown_mime, parse_src};
use gentle_core::remote::pal;
use gentle_core::remote::wire::ImageRef;

use super::server::sha256_hex;

/// The bytes of base64 image data.
pub(super) fn decode(data: &str) -> Option<Vec<u8>> {
    STANDARD.decode(data.as_bytes()).ok()
}

/// How the phone names base64 image data ([`gentle_core::remote::wire::Digest`]).
pub(super) fn digest(data: &str) -> Option<ImageRef> {
    let bytes = decode(data)?;
    Some(ImageRef {
        id: sha256_hex(&bytes),
        mime: pal::mime(&bytes),
        size: bytes.len() as u64,
    })
}

/// A Markdown image's bytes and type: a base64 `data:` URI, or a regular
/// file whose path, symlinks resolved, stays inside `root` and out of the
/// app's own folder; either a PNG, JPEG, GIF or WebP of at most
/// [`MAX_MARKDOWN_BYTES`]. `None` for anything else.
pub(super) fn markdown_image(root: &Path, src: &str) -> Option<(Vec<u8>, &'static str)> {
    let bytes = match parse_src(src)? {
        Src::Data(payload) => decode(payload)?,
        Src::Path(path) => {
            let root = root.canonicalize().ok()?;
            // An absolute `path` replaces `root`.
            let file = root.join(path).canonicalize().ok()?;
            if !file.starts_with(&root)
                || super::folders::is_own(&file)
                || !file.metadata().ok()?.is_file()
            {
                return None;
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&file)
                .ok()?
                .take(MAX_MARKDOWN_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            bytes
        }
    };
    if bytes.len() as u64 > MAX_MARKDOWN_BYTES {
        return None;
    }
    let mime = markdown_mime(&bytes)?;
    Some((bytes, mime))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::features::remote::FixtureFolder;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn data_is_named_by_the_sha256_of_its_bytes() {
        let data = STANDARD.encode(PNG);
        assert_eq!(
            digest(&data),
            Some(ImageRef {
                id: sha256_hex(PNG),
                mime: "image/png",
                size: PNG.len() as u64,
            })
        );
        assert_eq!(digest("!!not base64"), None);
    }

    #[test]
    fn markdown_images_come_only_from_files_inside_the_folder() {
        let outside = FixtureFolder::new("markdown-outside");
        let root = FixtureFolder::new("markdown-root");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("docs/shot.png"), PNG).unwrap();
        fs::write(root.join("notes.txt"), "not an image").unwrap();
        fs::write(outside.join("secret.png"), PNG).unwrap();
        let served =
            |src: &str| markdown_image(&root, src).map(|(bytes, mime)| (bytes.len(), mime));
        let png = Some((PNG.len(), "image/png"));
        assert_eq!(served("docs/shot.png"), png);
        assert_eq!(served("docs/../docs/shot.png"), png);
        let inside = root.join("docs/shot.png");
        assert_eq!(served(&inside.to_string_lossy()), png);
        #[cfg(unix)]
        assert_eq!(served(&format!("file://{}", inside.display())), png);
        let escape = format!(
            "../{}/secret.png",
            outside.file_name().unwrap().to_string_lossy()
        );
        let absolute = outside.join("secret.png").to_string_lossy().into_owned();
        for src in [
            escape.as_str(),
            absolute.as_str(),
            "notes.txt",
            "docs",
            "missing.png",
            "https://example.com/shot.png",
        ] {
            assert_eq!(served(src), None, "{src}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("secret.png"), root.join("link.png")).unwrap();
            std::os::unix::fs::symlink(&*outside, root.join("away")).unwrap();
            assert_eq!(served("link.png"), None);
            assert_eq!(served("away/secret.png"), None);
            // A symlink that stays inside is followed.
            std::os::unix::fs::symlink(root.join("docs/shot.png"), root.join("alias.png")).unwrap();
            assert_eq!(served("alias.png"), png);
        }
    }

    #[test]
    fn an_image_of_the_apps_own_folder_is_not_served() {
        let root = FixtureFolder::new("markdown-own");
        fs::create_dir_all(root.join("app")).unwrap();
        for file in ["app/a.png", "b.png"] {
            fs::write(root.join(file), PNG).unwrap();
        }
        assert!(markdown_image(&root, "app/a.png").is_some());
        super::super::folders::own(&root.join("app"));
        assert_eq!(markdown_image(&root, "app/a.png"), None);
        assert!(markdown_image(&root, "b.png").is_some());
    }

    #[test]
    fn markdown_images_are_bounded_images() {
        let root = FixtureFolder::new("markdown-bounded");
        let mut big = PNG.to_vec();
        big.resize(MAX_MARKDOWN_BYTES as usize + 1, 0);
        fs::write(root.join("big.png"), &big).unwrap();
        big.truncate(MAX_MARKDOWN_BYTES as usize);
        fs::write(root.join("limit.png"), &big).unwrap();
        assert_eq!(markdown_image(&root, "big.png"), None);
        assert_eq!(
            markdown_image(&root, "limit.png").map(|(bytes, _)| bytes.len()),
            Some(MAX_MARKDOWN_BYTES as usize)
        );
        let data =
            |mime: &str, bytes: &[u8]| format!("data:{mime};base64,{}", STANDARD.encode(bytes));
        assert_eq!(
            markdown_image(&root, &data("image/png", PNG)),
            Some((PNG.to_vec(), "image/png"))
        );
        // The type comes from the bytes, not the URI.
        assert_eq!(markdown_image(&root, &data("image/png", b"<svg/>")), None);
        assert_eq!(markdown_image(&root, "data:image/png;base64,***"), None);
    }
}
