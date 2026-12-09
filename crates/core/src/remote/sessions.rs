use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::usage::time::{DAY, civil_from_days};

use super::protocol::ErrorCode;

const PAGE_SIZE: usize = 50;

/// Only continuation offsets issued by the pager are valid.
pub fn session_page(
    cursor: Option<&str>,
    total: usize,
) -> Result<(Range<usize>, Option<String>), ErrorCode> {
    let start = match cursor {
        None => 0,
        Some(cursor) => {
            let offset = cursor.parse::<usize>().map_err(|_| ErrorCode::BadRequest)?;
            if offset == 0
                || offset % PAGE_SIZE != 0
                || offset >= total
                || offset.to_string() != cursor
            {
                return Err(ErrorCode::BadRequest);
            }
            offset
        }
    };
    let end = start.saturating_add(PAGE_SIZE).min(total);
    Ok((start..end, (end < total).then(|| end.to_string())))
}

pub fn iso_modified(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(DAY));
    let time = seconds.rem_euclid(DAY);
    let hour = time / 3600;
    let minute = time / 60 % 60;
    let second = time % 60;
    let fraction = ms.rem_euclid(1000);
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{year:+07}")
    };
    format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:03}Z")
}

pub fn open_tab<'a>(
    path: &Path,
    tabs: &'a [(String, PathBuf)],
    same_file: impl Fn(&Path, &Path) -> bool,
) -> Option<&'a str> {
    tabs.iter()
        .find(|(_, open)| same_file(path, open))
        .map(|(tab, _)| tab.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_page_uses_opaque_offsets_and_omits_cursor_on_last_page() {
        assert_eq!(session_page(None, 0), Ok((0..0, None)));
        assert_eq!(session_page(None, 50), Ok((0..50, None)));
        let (first, next) = session_page(None, 101).unwrap();
        assert_eq!(first, 0..50);
        let (second, next) = session_page(next.as_deref(), 101).unwrap();
        assert_eq!(second, 50..100);
        assert_eq!(session_page(next.as_deref(), 101), Ok((100..101, None)));
    }

    #[test]
    fn sessions_reject_malformed_and_out_of_range_cursors() {
        for cursor in [
            "",
            "nope",
            "-50",
            "+50",
            " 50",
            "050",
            "0",
            "49",
            "150",
            "99999999999999999999999",
        ] {
            assert_eq!(
                session_page(Some(cursor), 101),
                Err(ErrorCode::BadRequest),
                "{cursor:?}"
            );
        }
        assert_eq!(session_page(Some("50"), 50), Err(ErrorCode::BadRequest));
    }

    #[test]
    fn sessions_modified_is_iso_8601_utc() {
        assert_eq!(iso_modified(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_modified(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(iso_modified(1_709_251_199_456), "2024-02-29T23:59:59.456Z");
    }

    #[test]
    fn sessions_picks_first_equivalent_open_tab() {
        let tabs = [
            ("other".into(), "/other/s.jsonl".into()),
            ("first".into(), "/alias/s.jsonl".into()),
            ("second".into(), "/project/s.jsonl".into()),
        ];
        let same = |a: &Path, b: &Path| {
            a == b || (a == Path::new("/project/s.jsonl") && b == Path::new("/alias/s.jsonl"))
        };
        assert_eq!(
            open_tab(Path::new("/project/s.jsonl"), &tabs, same),
            Some("first")
        );
        assert_eq!(open_tab(Path::new("/missing"), &tabs, same), None);
    }
}
