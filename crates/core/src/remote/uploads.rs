//! Phone uploads (`upload_begin` … `upload_end`): the limits a connection's
//! uploads keep and the file name the desktop stores a phone's file under.
//! Writing, classifying and removing the bytes is the app's.

use std::time::Duration;

use super::wire::head_slice;

/// Most decoded bytes one `upload_chunk` carries: its base64 stays well
/// under the 1 MiB frame.
pub const CHUNK_SIZE: u64 = 512 * 1024;

/// Largest upload accepted.
pub const MAX_UPLOAD_BYTES: u64 = 100 * 1024 * 1024;

/// Most uploads a connection keeps that no prompt has referenced yet, and so
/// the most one prompt can reference.
pub const MAX_PENDING: usize = 8;

/// How long a file a prompt referenced stays in the uploads folder.
pub const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const MAX_NAME_BYTES: usize = 255;
const FALLBACK_NAME: &str = "attachment";

/// The phone's file name as one safe path component: only its last `/` or
/// `\` component, control characters, line separators and characters
/// Windows refuses in names replaced by `_`, surrounding spaces and trailing
/// dots trimmed (so `.` and `..` are empty), at most 255 UTF-8 bytes;
/// `attachment` when nothing is left.
pub fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '\u{2028}' | '\u{2029}' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = head_slice(&cleaned, MAX_NAME_BYTES)
        .trim()
        .trim_end_matches(['.', ' ']);
    if name.is_empty() {
        FALLBACK_NAME.to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_keeps_only_its_last_component() {
        for (given, expected) in [
            ("report.pdf", "report.pdf"),
            ("../../etc/passwd", "passwd"),
            ("C:\\Users\\me\\notes.txt", "notes.txt"),
            ("/abs/photo.jpg", "photo.jpg"),
            ("dir/", "attachment"),
            ("..", "attachment"),
            (".", "attachment"),
            ("", "attachment"),
            ("   ", "attachment"),
            ("a/..", "attachment"),
            (".bashrc", ".bashrc"),
            ("name. ", "name"),
        ] {
            assert_eq!(sanitize_name(given), expected, "{given:?}");
        }
    }

    #[test]
    fn a_name_has_no_control_or_reserved_characters() {
        assert_eq!(sanitize_name("a\nb\u{0}c\u{2028}d.txt"), "a_b_c_d.txt");
        assert_eq!(
            sanitize_name("what?<is>:this|\"*.md"),
            "what__is__this___.md"
        );
    }

    #[test]
    fn a_name_is_at_most_255_bytes_on_a_char_boundary() {
        let long = "é".repeat(200);
        let name = sanitize_name(&long);
        assert_eq!(name.len(), 254);
        assert!(name.chars().all(|c| c == 'é'));
        assert_eq!(sanitize_name(&"a".repeat(300)).len(), 255);
    }
}
