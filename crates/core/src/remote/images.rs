//! `transcript_image` (docs/remote-protocol.md, Images): which image the
//! phone asks for, and what an assistant Markdown image's source may name.
//! Reading, decoding and the folder check are the app's.

use std::path::Path;

/// Largest Markdown image served.
pub const MAX_MARKDOWN_BYTES: u64 = 10 * 1024 * 1024;

/// What `transcript_image` downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A [`super::wire::ImageRef`]'s `id`.
    Image(String),
    /// An assistant Markdown image's `src`, as written.
    Src(String),
}

/// Where a Markdown image's bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Src<'a> {
    /// A `data:` URI's base64 payload.
    Data(&'a str),
    /// A local path, relative to the agent's folder or absolute; still to be
    /// checked against it.
    Path(&'a Path),
}

/// What `src` names; `None` for a URL the desktop doesn't serve (`http(s)`
/// and other schemes, a `data:` URI that isn't base64).
pub fn parse_src(src: &str) -> Option<Src<'_>> {
    let src = src.trim();
    if let Some(data) = src.strip_prefix("data:") {
        let (meta, payload) = data.split_once(',')?;
        return meta
            .ends_with(";base64")
            .then_some(Src::Data(payload.trim()));
    }
    let path = match src.strip_prefix("file://") {
        Some(path) => path,
        None if has_scheme(src) => return None,
        None => src,
    };
    (!path.is_empty()).then(|| Src::Path(Path::new(path)))
}

/// `text` starts with a URL scheme (`https:`); a single letter is a Windows
/// drive, not a scheme.
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The type of a Markdown image's bytes, when it is one the phone shows:
/// PNG, JPEG, GIF or WebP.
pub fn markdown_mime(bytes: &[u8]) -> Option<&'static str> {
    let mime = super::pal::mime(bytes);
    ["image/png", "image/jpeg", "image/gif", "image/webp"]
        .contains(&mime)
        .then_some(mime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_a_base64_data_uri_or_a_local_path() {
        assert_eq!(
            parse_src(" data:image/png;base64, iVBORw0K "),
            Some(Src::Data("iVBORw0K"))
        );
        assert_eq!(
            parse_src("docs/shot.png"),
            Some(Src::Path(Path::new("docs/shot.png")))
        );
        assert_eq!(
            parse_src("../outside.png"),
            Some(Src::Path(Path::new("../outside.png")))
        );
        assert_eq!(
            parse_src("/tmp/a.png"),
            Some(Src::Path(Path::new("/tmp/a.png")))
        );
        assert_eq!(
            parse_src("file:///tmp/a.png"),
            Some(Src::Path(Path::new("/tmp/a.png")))
        );
        assert_eq!(
            parse_src(r"C:\shots\a.png"),
            Some(Src::Path(Path::new(r"C:\shots\a.png")))
        );
        for src in [
            "https://example.com/a.png",
            "http://localhost:5173/a.png",
            "ftp://host/a.png",
            "data:image/svg+xml,<svg/>",
            "data:image/png;base64",
            "file://",
            "",
            "  ",
        ] {
            assert_eq!(parse_src(src), None, "{src:?}");
        }
    }

    #[test]
    fn only_the_image_types_the_phone_shows_count() {
        assert_eq!(markdown_mime(b"\x89PNG\r\n\x1a\n\0\0"), Some("image/png"));
        assert_eq!(
            markdown_mime(b"\xff\xd8\xff\xe0\0\x10JFIF"),
            Some("image/jpeg")
        );
        assert_eq!(markdown_mime(b"GIF89a\x01\0\x01\0"), Some("image/gif"));
        assert_eq!(markdown_mime(b"RIFF\x10\0\0\0WEBPVP8L"), Some("image/webp"));
        assert_eq!(markdown_mime(b"BM\0\0\0\0\0\0\0\0"), None);
        assert_eq!(markdown_mime(b"<svg xmlns=\"\"/>"), None);
        assert_eq!(markdown_mime(b"not an image"), None);
    }
}
