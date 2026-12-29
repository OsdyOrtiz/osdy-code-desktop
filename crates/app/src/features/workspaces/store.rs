//! Reading and writing `workspaces.json` under the user's data dir.

use std::path::{Path, PathBuf};

use serde::Deserialize as _;
use serde_json::Value;

use super::{SavedPane, SavedState};
use crate::shared::pane::PaneTree;

fn file_path() -> Option<PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join("workspaces.json"))
}

/// The saved list; empty when there is none or it can't be read.
pub fn load() -> SavedState {
    file_path()
        .and_then(|path| load_from(&path))
        .unwrap_or_default()
}

/// The saved list. Gentle Tower panes from older builds read as Osdy Office
/// (see [`restore_tower_as_office`]). Panes this build can't restore (a kind
/// from a newer build, say) are dropped, keeping every workspace and tab
/// around them. A file that still doesn't read is copied aside before the
/// list starts empty, since the next save replaces it.
pub(crate) fn load_from(path: &Path) -> Option<SavedState> {
    let text = std::fs::read_to_string(path).ok()?;
    if let Ok(state) = serde_json::from_str(&text) {
        return Some(state);
    }
    let lenient = serde_json::from_str::<Value>(&text)
        .ok()
        .map(restore_tower_as_office)
        .map(drop_unknown_panes)
        .and_then(|value| serde_json::from_value(value).ok());
    if lenient.is_none() {
        let _ = std::fs::copy(path, path.with_extension("json.unreadable"));
    }
    lenient
}

fn saved_layout(tab: &Value) -> Option<PaneTree<Value>> {
    PaneTree::deserialize(tab.get("layout")?).ok()
}

/// The saved index `node[key]` into `len` items, as the window clamps it.
fn saved_index(node: &Value, key: &str, len: usize) -> usize {
    let index = node.get(key).and_then(Value::as_u64).unwrap_or(0) as usize;
    index.min(len.saturating_sub(1))
}

/// Where the selection `was` lands among the items `left` (by their old
/// index): the same item, else the `office`, else the one before it.
fn selection_left(left: &[usize], was: usize, office: Option<usize>) -> usize {
    let at = |index| left.iter().position(|i| *i == index);
    at(was)
        .or_else(|| office.and_then(at))
        .or_else(|| left.iter().rposition(|i| *i < was))
        .unwrap_or(0)
}

/// Osdy Office replaced Gentle Tower: a saved Tower pane becomes the Office,
/// where it was. A window has one Office, so of several Tower and Office
/// panes one stays: the one on screen, else the Office there already was,
/// else one its workspace shows. The panes and tabs around the others stay,
/// and the selection with them. A state without Tower is left as it is.
fn restore_tower_as_office(mut state: Value) -> Value {
    let Some(workspaces) = state.get("workspaces").and_then(Value::as_array) else {
        return state;
    };
    let current = saved_index(&state, "current", workspaces.len());
    let mut has_tower = false;
    let mut best = None;
    for (w, workspace) in workspaces.iter().enumerate() {
        let Some(tabs) = workspace.get("tabs").and_then(Value::as_array) else {
            continue;
        };
        let active = saved_index(workspace, "active_tab", tabs.len());
        for (t, tab) in tabs.iter().enumerate() {
            let leaves = saved_layout(tab).map_or_else(Vec::new, |layout| layout.leaves());
            for (l, leaf) in leaves.iter().enumerate() {
                let office = match leaf["kind"].as_str() {
                    Some("office") => true,
                    Some("tower") => false,
                    _ => continue,
                };
                // A corrupt pane must not displace a usable one before recovery.
                let mut candidate = (*leaf).clone();
                candidate["kind"] = "office".into();
                if serde_json::from_value::<SavedPane>(candidate).is_err() {
                    continue;
                }
                has_tower |= !office;
                let shown = t == active;
                let rank = (shown && w == current, office, shown);
                if best.is_none_or(|(top, _)| rank > top) {
                    best = Some((rank, (w, t, l)));
                }
            }
        }
    }
    let Some((_, (w, t, l))) = best.filter(|_| has_tower) else {
        return state;
    };
    let workspaces = state["workspaces"].as_array_mut().into_iter().flatten();
    for (index, workspace) in workspaces.enumerate() {
        keep_one_office(workspace, (index == w).then_some((t, l)));
    }
    state
}

/// `workspace` with its Tower or Office pane at `office` (tab and leaf) as
/// the Office and without any other.
fn keep_one_office(workspace: &mut Value, office: Option<(usize, usize)>) {
    let Some(tabs) = workspace.get_mut("tabs").and_then(Value::as_array_mut) else {
        return;
    };
    let count = tabs.len();
    let mut left = Vec::new();
    let mut index = 0;
    tabs.retain_mut(|tab| {
        let t = index;
        index += 1;
        let keep = keep_one_office_in_tab(tab, office.filter(|o| o.0 == t).map(|o| o.1));
        if keep {
            left.push(t);
        }
        keep
    });
    if left.len() != count {
        let active = saved_index(workspace, "active_tab", count);
        workspace["active_tab"] = selection_left(&left, active, office.map(|o| o.0)).into();
    }
}

/// [`keep_one_office`] for one tab; false when no pane is left in it.
fn keep_one_office_in_tab(tab: &mut Value, office: Option<usize>) -> bool {
    // Left for `drop_unknown_panes`.
    let Some(layout) = saved_layout(tab) else {
        return true;
    };
    let mut left = Vec::new();
    let mut index = 0;
    let kept = layout.filter_map(&mut |leaf: &Value| {
        let l = index;
        index += 1;
        let mut leaf = leaf.clone();
        if matches!(leaf["kind"].as_str(), Some("tower" | "office")) {
            if office != Some(l) {
                return None;
            }
            leaf["kind"] = "office".into();
        }
        left.push(l);
        Some(leaf)
    });
    let Some(kept) = kept else {
        return false;
    };
    if left.len() != index {
        let focused = saved_index(tab, "focused", index);
        tab["focused"] = selection_left(&left, focused, office).into();
    }
    tab["layout"] = serde_json::json!(kept);
    true
}

/// `state` without the panes that don't read as a [`SavedPane`]: a split
/// keeps its other side, a tab left without panes goes, and the focused
/// pane and active tab fall back to the first.
fn drop_unknown_panes(mut state: Value) -> Value {
    let Some(workspaces) = state.get_mut("workspaces").and_then(Value::as_array_mut) else {
        return state;
    };
    for workspace in workspaces {
        let Some(tabs) = workspace.get_mut("tabs").and_then(Value::as_array_mut) else {
            continue;
        };
        let before = tabs.len();
        tabs.retain_mut(
            |tab| match tab.get_mut("layout").map(Value::take).and_then(prune) {
                Some((layout, changed)) => {
                    tab["layout"] = layout;
                    if changed {
                        tab["focused"] = 0.into();
                    }
                    true
                }
                None => false,
            },
        );
        if tabs.len() != before {
            workspace["active_tab"] = 0.into();
        }
    }
    state
}

/// A layout without its unreadable leaves, and whether any went; `None`
/// when none is left.
fn prune(node: Value) -> Option<(Value, bool)> {
    if let Some(leaf) = node.get("leaf") {
        return serde_json::from_value::<SavedPane>(leaf.clone())
            .is_ok()
            .then_some((node, false));
    }
    let split = node.get("split")?;
    let first = split.get("first").cloned().and_then(prune);
    let second = split.get("second").cloned().and_then(prune);
    match (first, second) {
        (Some((first, a)), Some((second, b))) => {
            let mut node = node;
            node["split"]["first"] = first;
            node["split"]["second"] = second;
            Some((node, a || b))
        }
        (Some((only, _)), None) | (None, Some((only, _))) => Some((only, true)),
        (None, None) => None,
    }
}

pub fn save(state: &SavedState) -> std::io::Result<()> {
    match file_path() {
        Some(path) => save_to(&path, state),
        None => Ok(()),
    }
}

/// Written to a sibling and renamed over, so a crash mid-write keeps the old list.
pub(super) fn save_to(path: &Path, state: &SavedState) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(state).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}
