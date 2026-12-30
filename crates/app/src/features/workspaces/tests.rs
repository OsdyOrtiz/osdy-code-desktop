use std::path::PathBuf;

use super::store::{load_from, save_to};
use super::{
    Badge, BadgeColor, BadgeIcon, SavedPane, SavedState, SavedTab, SavedWorkspace, TabLayout,
    VERSION,
};
use crate::shared::pane::{PaneKind, PaneTree, SplitAxis};

#[test]
fn browser_tab_saved_pane_round_trips_url_and_profile() {
    let json = serde_json::json!({
        "kind": "browser",
        "cwd": ".",
        "browser": {"url": "https://example.com/", "profile": "named:work"}
    });
    let saved: SavedPane = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), json);
}

#[test]
fn browser_tab_saved_pane_reads_legacy_panes_without_browser_payload() {
    let json = serde_json::json!({"kind": "agent", "cwd": "."});
    let saved: SavedPane = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), json);
}

#[test]
fn a_database_pane_saves_its_connections_id_and_its_file() {
    let json = serde_json::json!({
        "kind": "database",
        "cwd": ".",
        "database": {"connection": "a1", "file": "report.sql"}
    });
    let saved: SavedPane = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), json);
}

fn sample() -> SavedState {
    let agent = SavedPane {
        browser: None,
        database: None,
        kind: PaneKind::Agent,
        cwd: PathBuf::from("/tmp/project"),
        path: None,
        session: Some(PathBuf::from("/tmp/sessions/a.jsonl")),
    };
    let terminal = SavedPane {
        browser: None,
        database: None,
        kind: PaneKind::Terminal,
        cwd: PathBuf::from("/tmp/project"),
        path: None,
        session: None,
    };
    let file = SavedPane {
        browser: None,
        database: None,
        kind: PaneKind::File,
        cwd: PathBuf::from("/tmp/project"),
        path: Some(PathBuf::from("/tmp/project/README.md")),
        session: None,
    };
    SavedState {
        version: VERSION,
        current: 1,
        workspaces: vec![
            SavedWorkspace {
                name: "Default".into(),
                root: PathBuf::from("/tmp"),
                tabs: vec![SavedTab {
                    layout: PaneTree::Leaf(agent.clone()),
                    pinned: true,
                    focused: 0,
                }],
                active_tab: 0,
                last_active: 10,
                badge: Badge::default(),
                sidebar_expanded: true,
                group: None,
            },
            SavedWorkspace {
                name: "project".into(),
                root: PathBuf::from("/tmp/project"),
                tabs: vec![SavedTab {
                    pinned: false,
                    layout: PaneTree::Split {
                        axis: SplitAxis::Horizontal,
                        ratio: 0.4,
                        first: Box::new(PaneTree::Leaf(agent)),
                        second: Box::new(PaneTree::Split {
                            axis: SplitAxis::Vertical,
                            ratio: 0.5,
                            first: Box::new(PaneTree::Leaf(terminal)),
                            second: Box::new(PaneTree::Leaf(file)),
                        }),
                    },
                    focused: 2,
                }],
                active_tab: 0,
                last_active: 20,
                sidebar_expanded: false,
                group: None,
                badge: Badge {
                    icon: Some(BadgeIcon::Rocket),
                    color: Some(BadgeColor::Teal),
                },
            },
        ],
        groups: Vec::new(),
        sidebar: false,
        tab_layout: TabLayout::Vertical,
        tabs_sidebar_width: 300.,
        files_sidebar_width: 350.,
        sidebar_compact: true,
        files_sidebar_compact: true,
    }
}

/// An icon or color saved by a newer build reads as unset, keeping the rest
/// of the badge and the workspace.
#[test]
fn unknown_badge_values_read_as_unset() {
    let mut json = serde_json::to_value(sample()).unwrap();
    json["workspaces"][1]["badge"]["icon"] = "unicorn".into();
    let state: SavedState = serde_json::from_value(json).unwrap();
    assert_eq!(
        state.workspaces[1].badge,
        Badge {
            icon: None,
            color: Some(BadgeColor::Teal),
        }
    );
    // A workspace without a chosen badge doesn't write one.
    let plain = serde_json::to_value(&state.workspaces[0]).unwrap();
    assert!(plain.get("badge").is_none());
}

#[test]
fn restores_legacy_compact_rail_and_width() {
    let state: SavedState = serde_json::from_value(serde_json::json!({
        "workspaces": [], "tab_layout": "vertical",
        "sidebar_compact": true, "sidebar_width": 340.
    }))
    .unwrap();
    assert!(state.sidebar_compact);
    assert_eq!(state.tabs_sidebar_width, 340.);
    assert_eq!(state.files_sidebar_width, 260.);
    let stored = serde_json::to_value(state).unwrap();
    assert_eq!(stored["sidebar_width"], 340.);
    assert!(stored.get("tabs_sidebar_width").is_none());
}

#[test]
fn mixed_sidebar_width_keys_keep_workspaces_and_prefer_modern_width() {
    let mut json = serde_json::to_value(sample()).unwrap();
    json["sidebar_width"] = 371.0.into();
    json["tabs_sidebar_width"] = 333.0.into();
    json["files_sidebar_width"] = 302.0.into();
    let state: SavedState = serde_json::from_value(json).unwrap();
    assert_eq!(state.workspaces, sample().workspaces);
    assert_eq!(state.tabs_sidebar_width, 333.);
    assert_eq!(state.files_sidebar_width, 302.);
    assert_eq!(serde_json::to_value(&state).unwrap()["sidebar_width"], 333.);
}

#[test]
fn legacy_hidden_tabs_restore_saved_orientation_and_keep_other_fields() {
    for (layout, compact) in [
        ("vertical", false),
        ("vertical", true),
        ("horizontal", true),
    ] {
        let mut expected = serde_json::to_value(sample()).unwrap();
        expected["tab_layout"] = layout.into();
        expected["sidebar_compact"] = compact.into();
        expected
            .as_object_mut()
            .unwrap()
            .remove("tabs_sidebar_hidden");
        let mut legacy = expected.clone();
        legacy["tabs_sidebar_hidden"] = true.into();
        let restored: SavedState = serde_json::from_value(legacy).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), expected);
    }
}

#[test]
fn json_round_trip() {
    let state = sample();
    let json = serde_json::to_string(&state).unwrap();
    let back: SavedState = serde_json::from_str(&json).unwrap();
    assert_eq!(back, state);
    // Optional fields stay out of the file and default back in.
    assert!(!json.contains("\"path\":null"));
    let minimal: SavedState =
        serde_json::from_str(r#"{"workspaces":[{"name":"x","root":"/x"}]}"#).unwrap();
    assert_eq!(minimal.workspaces[0].tabs.len(), 0);
    assert_eq!(minimal.current, 0);
    // A file from before the sidebar was saved keeps it showing.
    assert!(minimal.sidebar);
    assert!(minimal.workspaces[0].sidebar_expanded);
    assert_eq!(minimal.tab_layout, TabLayout::Horizontal);
    assert!(!minimal.sidebar_compact);
    assert!(back.sidebar_compact);
    // The Files icon rail round-trips; older files keep the expanded Files sidebar.
    assert!(!minimal.files_sidebar_compact);
    assert!(back.files_sidebar_compact);
    for shown in [true, false] {
        let old: SavedState = serde_json::from_value(serde_json::json!({
            "workspaces": [], "sidebar": shown
        }))
        .unwrap();
        assert_eq!((old.sidebar, old.files_sidebar_compact), (shown, false));
    }
    assert!(minimal.workspaces[0].tabs.is_empty());
    assert!(back.workspaces[0].tabs[0].pinned);
    // Both sidebar widths round-trip and legacy files default to 260.
    assert_eq!(back.tabs_sidebar_width, 300.);
    assert_eq!(back.files_sidebar_width, 350.);
    assert_eq!(
        minimal.tabs_sidebar_width,
        gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH
    );
    assert_eq!(
        minimal.files_sidebar_width,
        gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH
    );

    // Data saved before this feature must still load without layout or pin fields.
    let mut legacy = serde_json::to_value(&state).unwrap();
    legacy.as_object_mut().unwrap().remove("tab_layout");
    legacy.as_object_mut().unwrap().remove("sidebar_width");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("files_sidebar_width");
    legacy["workspaces"][0]["tabs"][0]
        .as_object_mut()
        .unwrap()
        .remove("pinned");
    let old: SavedState = serde_json::from_value(legacy).unwrap();
    assert_eq!(old.tab_layout, TabLayout::Horizontal);
    assert!(!old.workspaces[0].tabs[0].pinned);
    assert_eq!(old.tabs_sidebar_width, 260.);
    assert_eq!(old.files_sidebar_width, 260.);
    assert_eq!(SavedState::default().sidebar, minimal.sidebar);
}

#[test]
fn file_round_trip() {
    let dir = std::env::temp_dir().join(format!("gentle-ws-test-{}", std::process::id()));
    let path = dir.join("nested").join("workspaces.json");
    let state = sample();
    save_to(&path, &state).unwrap();
    assert_eq!(load_from(&path), Some(state));
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(load_from(&path), None);
    let _ = std::fs::remove_dir_all(dir);
}

fn workspace_groups_fixture() -> serde_json::Value {
    // The v1 shape from before groups: don't generate this input with the
    // serializer under test. Keep a pinned agent and a focused split pane.
    serde_json::from_str(r#"{
        "version":1, "current":1,
        "workspaces":[
            {"name":"Default", "root":"/tmp", "tabs":[
                {"layout":{"leaf":{"kind":"agent","cwd":"/tmp/project","session":"/tmp/sessions/a.jsonl"}},"pinned":true,"focused":0}
            ],"active_tab":0,"last_active":10,"sidebar_expanded":true},
            {"name":"project", "root":"/tmp/project", "tabs":[
                {"layout":{"split":{"axis":"horizontal","ratio":0.4,
                    "first":{"leaf":{"kind":"agent","cwd":"/tmp/project","session":"/tmp/sessions/a.jsonl"}},
                    "second":{"split":{"axis":"vertical","ratio":0.5,
                        "first":{"leaf":{"kind":"terminal","cwd":"/tmp/project"}},
                        "second":{"leaf":{"kind":"file","cwd":"/tmp/project","path":"/tmp/project/README.md"}}
                    }}
                }},"pinned":false,"focused":2}
            ],"active_tab":0,"last_active":20,"badge":{"icon":"rocket","color":"teal"},"sidebar_expanded":false}
        ],
        "sidebar":false,"tab_layout":"vertical","sidebar_width":300.0,"files_sidebar_width":350.0,
        "sidebar_compact":true,"files_sidebar_compact":true
    }"#).unwrap()
}

fn workspace_groups_file(label: &str, input: &serde_json::Value) -> serde_json::Value {
    let dir = std::env::temp_dir().join(format!("gentle-ws-groups-{label}-{}", std::process::id()));
    let path = dir.join("workspaces.json");
    let bytes = serde_json::to_vec(input).unwrap();
    std::fs::create_dir(&dir).unwrap();
    let result = (|| {
        std::fs::write(&path, &bytes).ok()?;
        let loaded = load_from(&path)?;
        let unchanged_on_load = std::fs::read(&path).ok()? == bytes;
        save_to(&path, &loaded).ok()?;
        let written = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        Some((unchanged_on_load, written, load_from(&path) == Some(loaded)))
    })();
    let backed_up = dir.join("workspaces.json.unreadable").exists();
    std::fs::remove_dir_all(&dir).unwrap();
    let (unchanged_on_load, written, reloads) = result.expect("workspace list loads and saves");
    assert!(
        unchanged_on_load,
        "loading must not touch the original file"
    );
    assert!(
        !backed_up,
        "valid workspace data must not be treated as unreadable"
    );
    assert!(reloads, "the saved file restores the same model");
    written
}

#[test]
fn workspace_groups_keep_a_v1_file_without_groups_identical() {
    let legacy = workspace_groups_fixture();
    assert_eq!(legacy["version"], 1);
    assert!(legacy.get("groups").is_none());
    assert!(
        legacy["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w.get("group").is_none())
    );
    assert_eq!(workspace_groups_file("legacy", &legacy), legacy);
}

#[test]
fn workspace_groups_round_trip_order_membership_badge_and_collapsed_state() {
    let mut grouped = workspace_groups_fixture();
    grouped["groups"] = serde_json::json!([
        {"id": 7, "name": "Work", "badge": {"icon": "rocket", "color": "teal"}, "collapsed": true, "remote_id": ([42u8; 16])},
        {"id": 2, "name": "Side projects"}
    ]);
    grouped["workspaces"][1]["group"] = 7.into();
    let saved = workspace_groups_file("round-trip", &grouped);
    assert_eq!(saved, grouped);
    let state: SavedState = serde_json::from_value(saved).unwrap();
    assert_eq!(state.groups[0].wire_id(), "g.KioqKioqKioqKioqKioqKg");
    assert_eq!(state.groups[1].wire_id(), "g.primary.2");
}

#[test]
fn workspace_groups_drop_missing_and_invalid_refs_without_losing_workspace_data() {
    let legacy = workspace_groups_fixture();
    let mut invalid = legacy.clone();
    invalid["groups"] = serde_json::json!([
        {"id": 7, "name": "Work"},
        {"id": 7, "name": "Duplicate"},
        {"id": 0, "name": "Invalid id"},
        {"id": 4, "name": ""},
        {"id": 5, "name": []},
        null
    ]);
    invalid["workspaces"][0]["group"] = 42.into();
    invalid["workspaces"][1]["group"] = serde_json::json!({"id": 7});
    let mut expected = legacy.clone();
    expected["groups"] = serde_json::json!([{"id": 7, "name": "Work"}]);
    assert_eq!(workspace_groups_file("invalid", &invalid), expected);

    invalid["groups"] = serde_json::json!({"id": 7, "name": "Work"});
    invalid["workspaces"][1]["group"] = 7.into();
    assert_eq!(workspace_groups_file("invalid-list", &invalid), legacy);
}

/// A newer build saved a pane kind this one doesn't know (as the History
/// pane was for older builds): the file still loads with every workspace,
/// and only that pane goes.
#[test]
fn unknown_pane_kinds_drop_only_those_panes() {
    let dir = std::env::temp_dir().join(format!("gentle-ws-unknown-{}", std::process::id()));
    let path = dir.join("workspaces.json");
    std::fs::create_dir_all(&dir).unwrap();
    let mut json = serde_json::to_value(sample()).unwrap();
    // Workspace 1: the file pane (second of the inner split) becomes unknown.
    json["workspaces"][1]["tabs"][0]["layout"]["split"]["second"]["split"]["second"]["leaf"]["kind"] =
        "from_a_newer_build".into();
    // Workspace 0: its only tab is unknown and goes; a second tab stays.
    json["workspaces"][0]["tabs"][0]["layout"]["leaf"]["kind"] = "from_a_newer_build".into();
    let kept = serde_json::to_value(&sample().workspaces[0].tabs[0]).unwrap();
    json["workspaces"][0]["tabs"]
        .as_array_mut()
        .unwrap()
        .push(kept);
    json["workspaces"][0]["active_tab"] = 1.into();
    std::fs::write(&path, json.to_string()).unwrap();

    let state = load_from(&path).expect("loads despite the unknown panes");
    assert_eq!(state.workspaces.len(), 2);
    assert_eq!(state.workspaces[0].tabs.len(), 1);
    assert_eq!(state.workspaces[0].active_tab, 0);
    let tab = &state.workspaces[1].tabs[0];
    let kinds: Vec<PaneKind> = tab.layout.leaves().iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [PaneKind::Agent, PaneKind::Terminal]);
    // The focused pane was the dropped one: focus falls back to the first.
    assert_eq!(tab.focused, 0);
    assert!(!dir.join("workspaces.json.unreadable").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// A file that doesn't read at all is kept aside before the next save
/// replaces it.
#[test]
fn an_unreadable_file_is_copied_aside() {
    let dir = std::env::temp_dir().join(format!("gentle-ws-unreadable-{}", std::process::id()));
    let path = dir.join("workspaces.json");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&path, "{ not json").unwrap();
    assert_eq!(load_from(&path), None);
    assert_eq!(
        std::fs::read_to_string(dir.join("workspaces.json.unreadable")).unwrap(),
        "{ not json"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_reached_another_way_keys_the_same_workspace() {
    let base = std::env::temp_dir().join(format!("ws-key-test-{}", std::process::id()));
    std::fs::create_dir_all(base.join("a")).unwrap();
    let canonical = dunce::canonicalize(base.join("a")).unwrap();
    // The explorer builds `dir.join(name)`; `ocd` passes a canonical path.
    assert_eq!(
        super::root_key(base.join("a").join("..").join("a")),
        canonical
    );
    assert_eq!(super::root_key(canonical.clone()), canonical);
    // A folder that can't be resolved keeps its path.
    let missing = base.join("missing");
    assert_eq!(super::root_key(missing.clone()), missing);
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_workspace_saved_with_a_non_canonical_root_is_still_found() {
    let base = std::env::temp_dir().join(format!("ws-find-test-{}", std::process::id()));
    std::fs::create_dir_all(base.join("a")).unwrap();
    std::fs::create_dir_all(base.join("b")).unwrap();
    // Saved before roots were canonical: `a/../a`.
    let roots = [base.join("b"), base.join("a").join("..").join("a")];
    let canonical = dunce::canonicalize(base.join("a")).unwrap();
    assert_eq!(super::find_root(roots.iter(), &canonical), Some(1));
    assert_eq!(super::find_root(roots.iter(), &base.join("missing")), None);
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_first_launch_puts_the_tabs_in_the_vertical_navigator() {
    assert_eq!(SavedState::default().tab_layout, TabLayout::Vertical);
}

/// Loading a file that still says the vertical tabs are hidden changes
/// nothing on disk; the next save drops the obsolete key and keeps the rest.
#[test]
fn legacy_hidden_file_is_unchanged_until_saved() {
    let dir = std::env::temp_dir().join(format!("gentle-ws-hidden-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("workspaces.json");
    let legacy = br#"{"tab_layout":"vertical","sidebar_compact":true,"tabs_sidebar_hidden":true,"workspaces":[{"name":"kept","root":"/kept"}]}"#;
    std::fs::write(&path, legacy).unwrap();
    let state = load_from(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().as_slice(), legacy);
    assert_eq!(state.tab_layout, TabLayout::Vertical);
    assert!(state.sidebar_compact);
    assert_eq!(state.workspaces[0].name, "kept");
    save_to(&path, &state).unwrap();
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(written.get("tabs_sidebar_hidden").is_none());
    assert_eq!(load_from(&path), Some(state));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A saved pane or layout as builds with Gentle Tower wrote it.
fn leaf(kind: &str) -> serde_json::Value {
    serde_json::json!({"leaf": {"kind": kind, "cwd": "/tmp/project"}})
}

fn beside(first: serde_json::Value, second: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"split": {
        "axis": "vertical", "ratio": 0.25, "first": first, "second": second
    }})
}

/// A workspace whose tabs are `(layout, focused)`.
fn space(tabs: &[(serde_json::Value, usize)], active: usize) -> serde_json::Value {
    let tabs: Vec<_> = tabs
        .iter()
        .map(|(layout, focused)| {
            serde_json::json!({"layout": layout, "pinned": false, "focused": focused})
        })
        .collect();
    serde_json::json!({
        "name": "project", "root": "/tmp/project", "tabs": tabs, "active_tab": active,
        "last_active": 20, "sidebar_expanded": true
    })
}

/// What a file with `spaces`, showing the one at `current`, loads and saves.
fn reloaded(label: &str, current: usize, spaces: &[serde_json::Value]) -> serde_json::Value {
    let mut file = workspace_groups_fixture();
    file["current"] = current.into();
    file["workspaces"] = spaces.into();
    let mut written = workspace_groups_file(label, &file);
    let workspaces = written["workspaces"].take();
    file["workspaces"] = serde_json::Value::Null;
    assert_eq!(written, file, "everything but the workspaces stays");
    workspaces
}

#[test]
fn malformed_active_tower_does_not_discard_a_valid_office() {
    let malformed = serde_json::json!({"leaf": {"kind": "tower"}});
    let loaded = reloaded(
        "malformed-active-tower",
        0,
        &[space(
            &[(leaf("office"), 0), (leaf("terminal"), 0), (malformed, 0)],
            2,
        )],
    );
    let tabs = loaded[0]["tabs"].as_array().unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0]["layout"], leaf("office"));
    assert_eq!(tabs[1]["layout"], leaf("terminal"));
}

#[test]
fn a_saved_tower_becomes_the_office_in_its_place() {
    // Tower was the window's only tab.
    assert_eq!(
        reloaded("tower-only", 0, &[space(&[(leaf("tower"), 0)], 0)]),
        serde_json::json!([space(&[(leaf("office"), 0)], 0)])
    );
    // Among other tabs and inside a split: nothing else moves, wherever the
    // selection was.
    for (active, focused) in [(1, 0), (1, 1), (1, 2), (2, 1)] {
        let tabs = |kind| {
            [space(
                &[
                    (leaf("agent"), 0),
                    (
                        beside(leaf("agent"), beside(leaf(kind), leaf("terminal"))),
                        focused,
                    ),
                    (leaf("history"), 0),
                ],
                active,
            )]
        };
        assert_eq!(
            reloaded("tower-split", 0, &tabs("tower")),
            serde_json::json!(tabs("office"))
        );
    }
}

#[test]
fn a_saved_tower_never_adds_a_second_office() {
    let agent = || (leaf("agent"), 0);
    let office = || (leaf("office"), 0);
    let tower = || (leaf("tower"), 0);

    // The Office there is stays; the tabs after the Tower that goes keep the
    // selection, and a Tower shown in another workspace leaves it nearby.
    assert_eq!(
        reloaded(
            "tower-office",
            0,
            &[
                space(&[tower(), office(), agent()], 2),
                space(&[agent(), tower()], 1),
            ],
        ),
        serde_json::json!([space(&[office(), agent()], 1), space(&[agent()], 0)])
    );
    // The Tower on screen stays on screen, as the Office.
    assert_eq!(
        reloaded(
            "tower-shown",
            1,
            &[
                space(&[agent(), office()], 0),
                space(&[agent(), tower()], 1)
            ],
        ),
        serde_json::json!([space(&[agent()], 0), space(&[agent(), office()], 1)])
    );
    // A workspace with nothing else is kept, empty.
    assert_eq!(
        reloaded(
            "tower-empty",
            0,
            &[space(&[office()], 0), space(&[tower()], 0)],
        ),
        serde_json::json!([space(&[office()], 0), space(&[], 0)])
    );
    // In one split, the panes beside the Tower that goes keep their places
    // and their focus, or the focus passes to the Office.
    for (focused, expected) in [(0, 0), (1, 2), (2, 1), (3, 2)] {
        assert_eq!(
            reloaded(
                "tower-beside",
                0,
                &[space(
                    &[(
                        beside(
                            beside(leaf("agent"), leaf("tower")),
                            beside(leaf("terminal"), leaf("office")),
                        ),
                        focused,
                    )],
                    0,
                )],
            ),
            serde_json::json!([space(
                &[(
                    beside(leaf("agent"), beside(leaf("terminal"), leaf("office"))),
                    expected,
                )],
                0,
            )])
        );
    }
}
