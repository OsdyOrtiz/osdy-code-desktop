//! Release notes and the desktop's independent seen-version policy.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::version::{is_newer, stable_parts};

pub const SETTINGS_KEY: &str = "whatsNew";

#[derive(Debug, PartialEq, Eq)]
pub enum Startup<'a> {
    Quiet,
    Remember,
    Show { after: Option<&'a str> },
}

pub fn startup<'a>(onboarded: bool, seen: Option<&'a str>, installed: &str) -> Startup<'a> {
    if !should_remember(seen, installed) {
        Startup::Quiet
    } else if !onboarded {
        Startup::Remember
    } else {
        Startup::Show {
            after: seen.filter(|version| stable_parts(version).is_some()),
        }
    }
}

pub fn seen_version(value: &Value) -> Option<&str> {
    let version = value.get("seen")?.as_str()?;
    stable_parts(version).map(|_| version)
}

pub fn seen_setting(version: &str) -> Value {
    json!({ "seen": version })
}

/// Never roll the seen version back, including on manual opens after a downgrade.
pub fn should_remember(seen: Option<&str>, installed: &str) -> bool {
    stable_parts(installed).is_some_and(|installed| {
        seen.and_then(stable_parts)
            .is_none_or(|seen| is_newer(installed, seen))
    })
}

/// The app-owned setting recording the last holiday greeting delivered.
pub const HOLIDAY_SETTINGS_KEY: &str = "holidayGreeting";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holiday {
    Christmas,
    NewYear,
}

/// The greeting for a local calendar date, and the year it celebrates:
/// December 31 and January 1 are the same New Year.
pub fn holiday_on((year, month, day): (i64, u32, u32)) -> Option<(Holiday, i64)> {
    match (month, day) {
        (12, 24 | 25) => Some((Holiday::Christmas, year)),
        (12, 31) => Some((Holiday::NewYear, year + 1)),
        (1, 1) => Some((Holiday::NewYear, year)),
        _ => None,
    }
}

pub fn holiday_setting((holiday, year): (Holiday, i64)) -> Value {
    let name = match holiday {
        Holiday::Christmas => "christmas",
        Holiday::NewYear => "new-year",
    };
    json!({ "seen": format!("{name}-{year}") })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: String,
    pub title: String,
    pub body: String,
    pub html_url: String,
    pub published_at: Option<String>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

impl GitHubRelease {
    fn notes(self) -> Option<ReleaseNotes> {
        let version = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        stable_parts(version)?;
        (!self.draft && !self.prerelease).then(|| ReleaseNotes {
            version: version.into(),
            title: self.name.unwrap_or_default(),
            body: self.body.unwrap_or_default(),
            html_url: self.html_url.unwrap_or_default(),
            published_at: self.published_at,
        })
    }
}

pub fn parse_release(json: &str) -> Result<Option<ReleaseNotes>, serde_json::Error> {
    Ok(serde_json::from_str::<GitHubRelease>(json)?.notes())
}

pub fn parse_releases(json: &str) -> Result<Vec<ReleaseNotes>, serde_json::Error> {
    Ok(serde_json::from_str::<Vec<GitHubRelease>>(json)?
        .into_iter()
        .filter_map(GitHubRelease::notes)
        .collect())
}

/// With no recorded lower bound, show only the installed release.
pub fn select_releases(
    mut releases: Vec<ReleaseNotes>,
    after: Option<&str>,
    installed: &str,
) -> Vec<ReleaseNotes> {
    let Some(upper) = stable_parts(installed) else {
        return Vec::new();
    };
    let lower = after.and_then(stable_parts);
    releases.retain(|release| {
        stable_parts(&release.version).is_some_and(|version| match lower {
            Some(lower) => is_newer(version, lower) && !is_newer(version, upper),
            None => version == upper,
        })
    });
    // Strict stable components make decimal length/digits a numeric sort key.
    releases.sort_by(|a, b| {
        let a = stable_parts(&a.version)
            .unwrap()
            .map(|part| (part.len(), part));
        let b = stable_parts(&b.version)
            .unwrap()
            .map(|part| (part.len(), part));
        b.cmp(&a)
    });
    releases.dedup_by(|a, b| a.version == b.version);
    releases
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fresh_install_seeds_silently_and_existing_profiles_show_once() {
        assert_eq!(startup(false, None, "2.4.0"), Startup::Remember);
        assert_eq!(startup(false, Some("2.4.0"), "2.4.0"), Startup::Quiet);
        assert_eq!(startup(true, None, "2.4.0"), Startup::Show { after: None });
        assert_eq!(
            startup(true, Some("bad"), "2.4.0"),
            Startup::Show { after: None }
        );
        assert_eq!(
            startup(true, Some("2.3.1"), "2.4.0"),
            Startup::Show {
                after: Some("2.3.1")
            }
        );
        assert_eq!(startup(true, Some("2.4.0"), "2.4.0"), Startup::Quiet);
        assert_eq!(startup(true, Some("2.5.0"), "2.4.0"), Startup::Quiet);
        assert_eq!(startup(true, None, "2.4.0-dev"), Startup::Quiet);
    }

    #[test]
    fn settings_round_trip_and_never_roll_back_the_seen_version() {
        let setting = seen_setting("2.4.0");
        assert_eq!(setting, json!({"seen": "2.4.0"}));
        assert_eq!(seen_version(&setting), Some("2.4.0"));
        for bad in [json!(null), json!("2.4.0"), json!({"seen": "2.04.0"})] {
            assert_eq!(seen_version(&bad), None);
        }
        assert!(should_remember(None, "2.4.0"));
        assert!(should_remember(Some("2.3.9"), "2.4.0"));
        assert!(!should_remember(Some("2.4.0"), "2.4.0"));
        assert!(!should_remember(Some("2.4.1"), "2.4.0"));
        assert!(!should_remember(None, "2.4.0-dev"));
    }

    #[test]
    fn holidays_repeat_every_year_and_new_year_spans_midnight() {
        for year in [2026, 2027] {
            for day in [24, 25] {
                assert_eq!(
                    holiday_on((year, 12, day)),
                    Some((Holiday::Christmas, year))
                );
            }
            let new_year = Some((Holiday::NewYear, year + 1));
            assert_eq!(holiday_on((year, 12, 31)), new_year);
            assert_eq!(holiday_on((year + 1, 1, 1)), new_year);
            for (month, day) in [(12, 23), (12, 26), (12, 30), (1, 2), (11, 24), (1, 31)] {
                assert_eq!(holiday_on((year, month, day)), None);
            }
        }
        assert_eq!(
            holiday_setting((Holiday::Christmas, 2026)),
            json!({"seen": "christmas-2026"})
        );
        assert_eq!(
            holiday_setting((Holiday::NewYear, 2027)),
            json!({"seen": "new-year-2027"})
        );
    }

    #[test]
    fn parses_tag_response_with_markdown_and_metadata() {
        let notes = parse_release(r##"{"tag_name":"v2.4.0","name":"Desktop","body":"# Hi\n- Notes","html_url":"https://github.com/example","published_at":"2026-02-01T01:00:00Z"}"##)
            .unwrap().unwrap();
        assert_eq!(
            notes,
            ReleaseNotes {
                version: "2.4.0".into(),
                title: "Desktop".into(),
                body: "# Hi\n- Notes".into(),
                html_url: "https://github.com/example".into(),
                published_at: Some("2026-02-01T01:00:00Z".into()),
            }
        );
        assert!(parse_release("not JSON").is_err());
    }

    #[test]
    fn selects_every_stable_release_in_the_interval_newest_first() {
        let notes = parse_releases(
            r#"[
            {"tag_name":"v2.8.2"}, {"tag_name":"2.10.0","body":null},
            {"tag_name":"v2.8.3"}, {"tag_name":"v2.9.0-rc.1"},
            {"tag_name":"2.11.0"}, {"tag_name":"v2.09.0"},
            {"tag_name":"v2.9.1","prerelease":true}, {"tag_name":"v2.9.2","draft":true},
            {"tag_name":"v2.10.0"}, {"tag_name":"v2.9.0"}
        ]"#,
        )
        .unwrap();
        let recent = select_releases(notes.clone(), Some("2.8.2"), "2.10.0");
        assert_eq!(
            recent
                .iter()
                .map(|r| r.version.as_str())
                .collect::<Vec<_>>(),
            ["2.10.0", "2.9.0", "2.8.3"]
        );
        assert_eq!(recent[0].body, "");
        let installed = select_releases(notes, None, "2.10.0");
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].version, "2.10.0");
        assert!(parse_releases("{}").is_err());
    }
}
