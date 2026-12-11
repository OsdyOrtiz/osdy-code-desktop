//! `genui_surfaces` and `genui_event`: the desktop's generative UI surfaces
//! (`gentle_ui`) for the phone, and the user's edits back to the agent
//! through the same `/gentle-ui:event` command the desktop's surfaces send
//! (docs/remote-protocol.md, "Generative UI").

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::protocol::{self, ErrorCode, MAX_FRAME};
use crate::genui::{self, Snapshot, export};
use crate::transcript;

/// Most bytes `summary` may hold, all lines together.
pub const SUMMARY_LIMIT: usize = 16 * 1024;
/// Most bytes `note` may hold.
pub const NOTE_LIMIT: usize = 16 * 1024;
/// How long `genui_event` waits for the extension's answer.
pub const EVENT_WAIT: Duration = Duration::from_secs(15);

/// The extension's surface ids (`gentle-ui.ts`' `SLUG`):
/// `^[a-z0-9][a-z0-9_-]{0,63}$`.
pub fn valid_surface_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    let tail = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_';
    matches!(bytes.first(), Some(b) if b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.len() <= 64
        && bytes[1..].iter().all(tail)
}

/// `genui_event`'s edits after validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub version: u64,
    pub changes: Vec<Value>,
    pub summary: Vec<String>,
    /// An object.
    pub spec: Value,
    pub note: Option<String>,
}

impl Event {
    /// The `/gentle-ui:event {json}` command the desktop's surfaces send.
    pub fn command(&self) -> String {
        genui::event_command_json(
            &self.id,
            self.version,
            &self.changes,
            &self.summary,
            &self.spec,
            self.note.as_deref(),
        )
    }
}

/// Validates `genui_surfaces`' params into the agent id and the surface
/// asked for, if any.
pub fn parse_surfaces(params: Value) -> Result<(String, Option<String>), String> {
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    let SurfacesParams { agent_id, id } =
        serde_json::from_value(params).map_err(|e| format!("Bad params: {e}"))?;
    agent_checked(&agent_id)?;
    match id {
        Some(Value::String(id)) if valid_surface_id(&id) => Ok((agent_id, Some(id))),
        None => Ok((agent_id, None)),
        Some(_) => Err(ID_RULE.into()),
    }
}

/// Validates `genui_event`'s params into the agent id and the edits.
pub fn parse_event(params: Value) -> Result<(String, Event), String> {
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    let EventParams {
        agent_id,
        id,
        version,
        changes,
        summary,
        spec,
        note,
    } = serde_json::from_value(params).map_err(|e| format!("Bad params: {e}"))?;
    agent_checked(&agent_id)?;
    if !valid_surface_id(&id) {
        return Err(ID_RULE.into());
    }
    let summary = match summary {
        Some(Value::String(line)) => vec![line],
        Some(Value::Array(lines)) => lines
            .into_iter()
            .map(|line| match line {
                Value::String(line) => Ok(line),
                _ => Err(()),
            })
            .collect::<Result<Vec<_>, ()>>()
            .map_err(|()| SUMMARY_RULE.to_string())?,
        _ => return Err(SUMMARY_RULE.into()),
    };
    if summary.iter().map(String::len).sum::<usize>() > SUMMARY_LIMIT {
        return Err(format!("summary must be at most {SUMMARY_LIMIT} bytes"));
    }
    let spec = spec
        .filter(Value::is_object)
        .ok_or_else(|| "spec must be an object".to_string())?;
    if note.as_ref().is_some_and(|note| note.len() > NOTE_LIMIT) {
        return Err(format!("note must be at most {NOTE_LIMIT} bytes"));
    }
    Ok((
        agent_id,
        Event {
            id,
            version,
            changes,
            summary,
            spec,
            note,
        },
    ))
}

const ID_RULE: &str = "id must match ^[a-z0-9][a-z0-9_-]{0,63}$";
const SUMMARY_RULE: &str = "summary must be a string or an array of strings";

fn agent_checked(agent_id: &str) -> Result<(), String> {
    if super::activity::valid_id(agent_id) {
        Ok(())
    } else {
        Err("agentId must be non-empty and at most 512 bytes".into())
    }
}

/// Each surface of the conversation at its latest version, in the order
/// the surfaces first appeared: what the desktop's `GenUi` rebuilds from
/// the same items (closed ones included).
pub fn latest(items: &[transcript::Item]) -> Vec<Snapshot> {
    let mut surfaces: Vec<Snapshot> = Vec::new();
    for item in items {
        let details = match item {
            transcript::Item::Tool { name, details, .. } if name == genui::TOOL => details,
            transcript::Item::Custom { kind, details, .. } if kind == genui::EVENT_MESSAGE => {
                details
            }
            _ => continue,
        };
        let Some(snapshot) = genui::snapshot(details) else {
            continue;
        };
        match surfaces.iter_mut().find(|known| known.id == snapshot.id) {
            Some(known) => *known = snapshot,
            None => surfaces.push(snapshot),
        }
    }
    surfaces
}

/// The surface `genui_event`'s accepted edits left at version `current`:
/// the conversation's record of that version, or, before it arrives, the
/// last one known with the spec the phone sent (the agent's own, for html).
pub fn adopted(items: &[transcript::Item], event: &Event, current: u64) -> Snapshot {
    let known = latest(items).into_iter().find(|s| s.id == event.id);
    match known {
        Some(snapshot) if snapshot.version == current => snapshot,
        Some(snapshot) => Snapshot {
            version: current,
            closed: false,
            spec: if snapshot.kind == "html" {
                snapshot.spec
            } else {
                event.spec.clone()
            },
            ..snapshot
        },
        None => Snapshot {
            id: event.id.clone(),
            version: current,
            kind: "diagram".into(),
            title: String::new(),
            spec: event.spec.clone(),
            closed: false,
        },
    }
}

/// Whether Pi's `get_commands` data lists the extension's
/// `/gentle-ui:event`, so it is never sent as a prompt.
pub fn lists_event_command(data: &Value) -> bool {
    data["commands"].as_array().is_some_and(|commands| {
        commands.iter().any(|command| {
            command["source"] == "extension"
                && command["name"].as_str() == Some(genui::EVENT_COMMAND)
        })
    })
}

/// The exports a surface carries for the phone.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Export {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mermaid: Option<String>,
}

/// One surface as the phone gets it (docs/remote-protocol.md, "Surface").
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Surface {
    pub id: String,
    pub version: u64,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub spec: Value,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<Export>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl Surface {
    /// `snapshot` with the exports of its kind that render.
    pub fn new(snapshot: Snapshot) -> Self {
        let export = (!snapshot.closed).then(|| exports(&snapshot)).flatten();
        Self {
            id: snapshot.id,
            version: snapshot.version,
            kind: snapshot.kind,
            title: snapshot.title,
            spec: snapshot.spec,
            closed: snapshot.closed,
            export,
            truncated: false,
        }
    }
}

/// The SVG (diagram, chart) and Mermaid (diagram, sequence, erd, state,
/// timeline) the desktop exports `snapshot` as; `None` when none renders.
fn exports(snapshot: &Snapshot) -> Option<Export> {
    let render = |format| {
        export::render(
            &snapshot.kind,
            &snapshot.title,
            &snapshot.spec,
            format,
            &export::Palette::default(),
        )
        .ok()
    };
    let formats = export::formats(&snapshot.kind);
    let svg = if formats.contains(&export::Format::Svg) {
        render(export::Format::Svg)
    } else if snapshot.kind == "chart" {
        // A chart's image export is the SVG the desktop rasterizes.
        render(export::Format::Png)
    } else {
        None
    };
    let mermaid = formats
        .contains(&export::Format::Mermaid)
        .then(|| render(export::Format::Mermaid))
        .flatten();
    (svg.is_some() || mermaid.is_some()).then_some(Export { svg, mermaid })
}

/// `surfaces` cut until `fits` holds: first without any export, then
/// without the largest specs, one by one. `None` when even that fails.
pub fn fit(mut surfaces: Vec<Surface>, fits: impl Fn(&[Surface]) -> bool) -> Option<Vec<Surface>> {
    if fits(&surfaces) {
        return Some(surfaces);
    }
    for surface in &mut surfaces {
        surface.export = None;
    }
    loop {
        if fits(&surfaces) {
            return Some(surfaces);
        }
        let largest = surfaces
            .iter_mut()
            .filter(|s| !s.spec.is_null())
            .map(|s| (serde_json::to_string(&s.spec).map_or(0, |t| t.len()), s))
            .reduce(|a, b| if b.0 > a.0 { b } else { a });
        let (_, surface) = largest?;
        surface.spec = Value::Null;
        surface.truncated = true;
    }
}

#[derive(Serialize)]
struct Surfaces<'a> {
    surfaces: &'a [Surface],
}

fn fits_frame(request_id: &str, result: &impl Serialize) -> bool {
    protocol::result(request_id, result).len() <= MAX_FRAME
}

/// `genui_surfaces`' response for `snapshots`, kept within the frame limit.
pub fn surfaces_frame(request_id: &str, snapshots: Vec<Snapshot>) -> String {
    let surfaces = snapshots.into_iter().map(Surface::new).collect();
    let fitted = fit(surfaces, |surfaces| {
        fits_frame(request_id, &Surfaces { surfaces })
    });
    match fitted {
        Some(surfaces) => protocol::result(
            request_id,
            &Surfaces {
                surfaces: &surfaces,
            },
        ),
        None => protocol::error(
            Some(request_id),
            ErrorCode::NotReady,
            "The surfaces exceed the frame limit",
            None,
        ),
    }
}

/// `genui_event`'s response: the surface the edits left, or the
/// extension's reason for refusing them.
pub fn outcome_frame(request_id: &str, outcome: Result<Snapshot, String>) -> String {
    let current = match outcome {
        Ok(current) => current,
        Err(error) => {
            return protocol::result(
                request_id,
                &serde_json::json!({"ok": false, "error": error}),
            );
        }
    };
    let accepted = |current: &Surface| serde_json::json!({"ok": true, "current": current});
    // A single surface always fits once its spec is left out.
    let fitted = fit(vec![Surface::new(current)], |surfaces| {
        fits_frame(request_id, &accepted(&surfaces[0]))
    })
    .and_then(|mut surfaces| surfaces.pop());
    match fitted {
        Some(current) => protocol::result(request_id, &accepted(&current)),
        None => protocol::error(
            Some(request_id),
            ErrorCode::NotReady,
            "The surface exceeds the frame limit",
            None,
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SurfacesParams {
    agent_id: String,
    /// Present means a surface id: `null` is not omission.
    #[serde(default, deserialize_with = "present")]
    id: Option<Value>,
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventParams {
    agent_id: String,
    id: String,
    version: u64,
    changes: Vec<Value>,
    /// Checked by hand: a string or an array of strings.
    #[serde(default)]
    summary: Option<Value>,
    #[serde(default)]
    spec: Option<Value>,
    #[serde(default)]
    note: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::transcript::{Item, ToolStatus};

    fn tool(args: Value, details: Value) -> Item {
        Item::Tool {
            call_id: "c".into(),
            name: genui::TOOL.into(),
            args,
            status: ToolStatus::Done,
            output: "ok".into(),
            images: vec![],
            details,
            duration_ms: None,
        }
    }

    fn event_message(details: Value) -> Item {
        Item::Custom {
            kind: genui::EVENT_MESSAGE.into(),
            text: "The user edited".into(),
            details,
        }
    }

    fn snapshot(id: &str, version: u64, kind: &str, spec: Value) -> Snapshot {
        Snapshot {
            id: id.into(),
            version,
            kind: kind.into(),
            title: String::new(),
            spec,
            closed: false,
        }
    }

    fn event(params: Value) -> Result<(String, Event), String> {
        parse_event(params)
    }

    fn valid_event() -> Value {
        json!({"agentId": "a1", "id": "sprint", "version": 1, "changes": [{"op": "order"}],
               "summary": ["Moved Login"], "spec": {"columns": []}})
    }

    #[test]
    fn surface_ids_are_the_extensions_slugs() {
        for id in ["ui-1", "a", "sprint_2", "0", &"a".repeat(64)] {
            assert!(valid_surface_id(id), "{id}");
        }
        for id in [
            "",
            "-a",
            "_a",
            "Sprint",
            "app:todo",
            "a b",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!valid_surface_id(id), "{id}");
        }
    }

    #[test]
    fn surfaces_params_name_an_agent_and_maybe_a_surface() {
        assert_eq!(
            parse_surfaces(json!({"agentId": "a1", "extra": 1})),
            Ok(("a1".into(), None))
        );
        assert_eq!(
            parse_surfaces(json!({"agentId": "a1", "id": "ui-2"})),
            Ok(("a1".into(), Some("ui-2".into())))
        );
        for params in [
            json!({}),
            json!({"agentId": ""}),
            json!({"agentId": "a".repeat(513)}),
            json!({"agentId": 1}),
            json!({"agentId": "a1", "id": "Bad id"}),
            json!({"agentId": "a1", "id": 3}),
            json!({"agentId": "a1", "id": null}),
            json!(["a1"]),
            Value::Null,
        ] {
            assert!(parse_surfaces(params.clone()).is_err(), "{params}");
        }
        assert_eq!(
            parse_surfaces(json!(["a1"])).unwrap_err(),
            "params must be an object"
        );
    }

    #[test]
    fn event_params_are_the_desktops_event() {
        assert_eq!(
            event(valid_event()),
            Ok((
                "a1".into(),
                Event {
                    id: "sprint".into(),
                    version: 1,
                    changes: vec![json!({"op": "order"})],
                    summary: vec!["Moved Login".into()],
                    spec: json!({"columns": []}),
                    note: None,
                }
            ))
        );
        // A single summary string is one line; a note is kept.
        let mut params = valid_event();
        params["summary"] = json!("Moved Login");
        params["note"] = json!("keep it small");
        let (_, parsed) = event(params).unwrap();
        assert_eq!(parsed.summary, vec!["Moved Login".to_string()]);
        assert_eq!(parsed.note.as_deref(), Some("keep it small"));
        // Exactly at the limits.
        let mut params = valid_event();
        params["summary"] = json!(["a".repeat(SUMMARY_LIMIT - 1), "b"]);
        params["note"] = json!("n".repeat(NOTE_LIMIT));
        assert!(event(params).is_ok());
    }

    #[test]
    fn event_params_reject_what_the_desktop_would_never_send() {
        let with = |key: &str, value: Value| {
            let mut params = valid_event();
            params[key] = value;
            params
        };
        let without = |key: &str| {
            let mut params = valid_event();
            params.as_object_mut().unwrap().remove(key);
            params
        };
        for (params, message) in [
            (json!(["a1", "sprint", 1]), "params must be an object"),
            (Value::Null, "params must be an object"),
            (
                with("agentId", json!("")),
                "agentId must be non-empty and at most 512 bytes",
            ),
            (
                with("id", json!("Sprint")),
                "id must match ^[a-z0-9][a-z0-9_-]{0,63}$",
            ),
            (
                with("id", json!("")),
                "id must match ^[a-z0-9][a-z0-9_-]{0,63}$",
            ),
            (
                with("summary", json!(["a".repeat(SUMMARY_LIMIT), "b"])),
                "summary must be at most 16384 bytes",
            ),
            (
                with("summary", json!("a".repeat(SUMMARY_LIMIT + 1))),
                "summary must be at most 16384 bytes",
            ),
            (
                with("summary", json!([1])),
                "summary must be a string or an array of strings",
            ),
            (
                with("summary", json!({})),
                "summary must be a string or an array of strings",
            ),
            (
                without("summary"),
                "summary must be a string or an array of strings",
            ),
            (with("spec", json!([])), "spec must be an object"),
            (with("spec", json!(null)), "spec must be an object"),
            (without("spec"), "spec must be an object"),
            (
                with("note", json!("n".repeat(NOTE_LIMIT + 1))),
                "note must be at most 16384 bytes",
            ),
        ] {
            assert_eq!(event(params.clone()).unwrap_err(), message, "{params}");
        }
        for params in [
            with("version", json!(-1)),
            with("version", json!(1.5)),
            with("version", json!("1")),
            without("version"),
            with("changes", json!({})),
            with("changes", json!(null)),
            without("changes"),
            without("id"),
            without("agentId"),
            with("note", json!(3)),
        ] {
            assert!(event(params.clone()).is_err(), "{params}");
        }
    }

    #[test]
    fn the_event_command_is_the_desktops() {
        let (_, parsed) = event(valid_event()).unwrap();
        let command = parsed.command();
        assert_eq!(
            command,
            genui::event_command_json(
                "sprint",
                1,
                &[json!({"op": "order"})],
                &["Moved Login".to_string()],
                &json!({"columns": []}),
                None
            )
        );
        assert!(command.starts_with("/gentle-ui:event {"));
        assert!(!command.contains('\n'));
    }

    #[test]
    fn latest_keeps_each_surfaces_last_version_in_first_appearance_order() {
        let items = vec![
            tool(
                json!({"action": "show", "id": "b"}),
                json!({"id": "b", "version": 1, "kind": "table", "title": "T", "spec": {"v": 1}}),
            ),
            tool(
                json!({"action": "show", "id": "a"}),
                json!({"id": "a", "version": 1, "kind": "diagram", "spec": {"nodes": []}}),
            ),
            // A running call without a result yet, and a docs request.
            tool(json!({"action": "update", "id": "b"}), Value::Null),
            event_message(json!({"request": "docs", "surface": "b", "version": 1})),
            event_message(
                json!({"id": "b", "version": 2, "kind": "table", "title": "T", "spec": {"v": 2}}),
            ),
            tool(
                json!({"action": "close", "id": "a"}),
                json!({"id": "a", "version": 1, "kind": "diagram", "title": "", "spec": null, "closed": true}),
            ),
        ];
        let latest = latest(&items);
        assert_eq!(
            latest
                .iter()
                .map(|s| (s.id.as_str(), s.version, s.closed))
                .collect::<Vec<_>>(),
            vec![("b", 2, false), ("a", 1, true)]
        );
        assert_eq!(latest[0].spec, json!({"v": 2}));
        assert!(super::latest(&[]).is_empty());
    }

    #[test]
    fn adopted_is_the_recorded_version_or_the_sent_spec() {
        let (_, sent) = event(valid_event()).unwrap();
        let shown = tool(
            json!({"action": "show"}),
            json!({"id": "sprint", "version": 1, "kind": "kanban", "title": "Sprint", "spec": {"columns": ["old"]}}),
        );
        // Not recorded yet: the last known one, at the new version, with the sent spec.
        let early = adopted(std::slice::from_ref(&shown), &sent, 2);
        assert_eq!(
            (
                early.version,
                early.kind.as_str(),
                early.title.as_str(),
                &early.spec
            ),
            (2, "kanban", "Sprint", &json!({"columns": []}))
        );
        // Recorded: the conversation's (normalized) copy.
        let recorded = event_message(json!({"id": "sprint", "version": 2, "kind": "kanban",
            "title": "Sprint", "spec": {"columns": ["normalized"]}}));
        let late = adopted(&[shown.clone(), recorded], &sent, 2);
        assert_eq!(late.spec, json!({"columns": ["normalized"]}));
        // An html page keeps the agent's spec.
        let page = tool(
            json!({"action": "show"}),
            json!({"id": "sprint", "version": 4, "kind": "html", "spec": {"html": "<p>"}}),
        );
        assert_eq!(adopted(&[page], &sent, 5).spec, json!({"html": "<p>"}));
        // Unknown to the desktop: only what the extension said.
        let unknown = adopted(&[], &sent, 2);
        assert_eq!((unknown.id.as_str(), unknown.version), ("sprint", 2));
    }

    #[test]
    fn the_event_command_must_be_an_extensions() {
        assert!(lists_event_command(&json!({"commands": [
            {"name": "other", "source": "extension"},
            {"name": "gentle-ui:event", "source": "extension"},
        ]})));
        assert!(!lists_event_command(&json!({"commands": [
            {"name": "gentle-ui:event", "source": "prompt"},
        ]})));
        assert!(!lists_event_command(&json!({"commands": []})));
        assert!(!lists_event_command(&json!({})));
    }

    #[test]
    fn surfaces_carry_the_exports_of_their_kind() {
        let diagram = Surface::new(snapshot(
            "a",
            1,
            "diagram",
            json!({"nodes": [{"id": "api", "label": "API"}]}),
        ));
        let export = diagram.export.clone().unwrap();
        assert!(export.svg.unwrap().starts_with("<svg"));
        assert!(export.mermaid.unwrap().contains("flowchart"));
        let chart = Surface::new(snapshot(
            "c",
            1,
            "chart",
            json!({"type": "line", "series": [{"values": [1, 2]}]}),
        ));
        let export = chart.export.unwrap();
        assert!(export.svg.is_some() && export.mermaid.is_none());
        let sequence = Surface::new(snapshot(
            "s",
            1,
            "sequence",
            json!({"participants": [{"id": "a"}, {"id": "b"}], "messages": [{"from": "a", "to": "b", "label": "hi"}]}),
        ));
        let export = sequence.export.unwrap();
        assert!(export.svg.is_none() && export.mermaid.is_some());
        // No export for the kind, an unparsable spec or a closed surface.
        assert_eq!(
            Surface::new(snapshot("t", 1, "table", json!({}))).export,
            None
        );
        assert_eq!(
            Surface::new(snapshot("d", 1, "diagram", json!(7))).export,
            None
        );
        let mut closed = snapshot("x", 2, "diagram", Value::Null);
        closed.closed = true;
        assert_eq!(
            serde_json::to_value(Surface::new(closed)).unwrap(),
            json!({"id": "x", "version": 2, "kind": "diagram", "spec": null, "closed": true})
        );
        let mut titled = snapshot("t", 3, "table", json!({"rows": []}));
        titled.title = "Rows".into();
        assert_eq!(
            serde_json::to_value(Surface::new(titled)).unwrap(),
            json!({"id": "t", "version": 3, "kind": "table", "title": "Rows", "spec": {"rows": []}})
        );
    }

    fn plain(id: &str, spec_bytes: usize, export: bool) -> Surface {
        Surface {
            id: id.into(),
            version: 1,
            kind: "table".into(),
            title: String::new(),
            spec: json!({"text": "x".repeat(spec_bytes)}),
            closed: false,
            export: export.then(|| Export {
                svg: Some("s".repeat(100)),
                mermaid: None,
            }),
            truncated: false,
        }
    }

    fn size(surfaces: &[Surface]) -> usize {
        serde_json::to_string(surfaces).unwrap().len()
    }

    #[test]
    fn fitting_drops_exports_first_then_the_largest_specs() {
        let all = vec![
            plain("a", 300, true),
            plain("b", 500, true),
            plain("c", 100, true),
        ];
        // Fits as is.
        assert_eq!(fit(all.clone(), |_| true), Some(all.clone()));
        // Without exports it fits: every export goes, the specs stay.
        let unexported = size(&all) - 300;
        let fitted = fit(all.clone(), |s| size(s) <= unexported).unwrap();
        assert!(fitted.iter().all(|s| s.export.is_none() && !s.truncated));
        // Then the largest spec goes first, and only as many as needed.
        let fitted = fit(all.clone(), |s| size(s) <= 700).unwrap();
        let cut: Vec<(&str, bool)> = fitted
            .iter()
            .map(|s| (s.id.as_str(), s.truncated))
            .collect();
        assert_eq!(cut, vec![("a", false), ("b", true), ("c", false)]);
        assert_eq!(fitted[1].spec, Value::Null);
        let fitted = fit(all.clone(), |s| size(s) <= 350).unwrap();
        let cut: Vec<bool> = fitted.iter().map(|s| s.truncated).collect();
        assert_eq!(cut, vec![true, true, false]);
        // Nothing fits.
        assert_eq!(fit(all, |_| false), None);
        assert_eq!(fit(vec![], |_| true), Some(vec![]));
    }

    #[test]
    fn the_surfaces_frame_stays_within_the_frame_limit() {
        let big = |id: &str| snapshot(id, 1, "html", json!({"html": "x".repeat(400 * 1024)}));
        let small = snapshot("small", 1, "table", json!({"rows": []}));
        let frame = surfaces_frame("g", vec![big("a"), small.clone(), big("b"), big("c")]);
        assert!(frame.len() <= MAX_FRAME);
        let value: Value = serde_json::from_str(&frame).unwrap();
        let surfaces = value["result"]["surfaces"].as_array().unwrap();
        let truncated: Vec<bool> = surfaces
            .iter()
            .map(|s| s.get("truncated") == Some(&json!(true)))
            .collect();
        // Two of the three large ones fit; the first largest one found goes.
        assert_eq!(truncated, vec![true, false, false, false]);
        assert_eq!(surfaces[0]["spec"], Value::Null);
        assert_eq!(surfaces[1]["spec"], json!({"rows": []}));
        // A frame that fits is the plain result.
        assert_eq!(
            serde_json::from_str::<Value>(&surfaces_frame("g", vec![small])).unwrap(),
            json!({"id": "g", "result": {"surfaces": [
                {"id": "small", "version": 1, "kind": "table", "spec": {"rows": []}}
            ]}})
        );
        assert_eq!(
            serde_json::from_str::<Value>(&surfaces_frame("g", vec![])).unwrap(),
            json!({"id": "g", "result": {"surfaces": []}})
        );
    }

    #[test]
    fn the_outcome_frame_is_ok_with_the_surface_or_the_error() {
        let current = snapshot("t", 2, "table", json!({"rows": []}));
        assert_eq!(
            serde_json::from_str::<Value>(&outcome_frame("g", Ok(current))).unwrap(),
            json!({"id": "g", "result": {"ok": true, "current":
                {"id": "t", "version": 2, "kind": "table", "spec": {"rows": []}}}})
        );
        assert_eq!(
            serde_json::from_str::<Value>(&outcome_frame("g", Err("stale".into()))).unwrap(),
            json!({"id": "g", "result": {"ok": false, "error": "stale"}})
        );
        let huge = snapshot("h", 2, "html", json!({"html": "\"".repeat(600 * 1024)}));
        let frame = outcome_frame("g", Ok(huge));
        assert!(frame.len() <= MAX_FRAME);
        let value: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(value["result"]["current"]["truncated"], true);
        assert_eq!(value["result"]["current"]["spec"], Value::Null);
    }
}
