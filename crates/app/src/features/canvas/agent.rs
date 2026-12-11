//! The agent floating over a canvas. The canvas' Agent button opens a
//! conversation in a card over the page, started with `GENTLE_CANVAS_FILE`
//! and the `gentle-canvas.ts` extension, whose tools drop requests in the
//! canvas' `.agent` folder. The open canvas picks them up, answers through
//! `gentle_core::canvas::agent` (edits as one undo step, pictures rasterized
//! here) and writes the answer beside each request.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gentle_core::canvas::Camera;
use gentle_core::canvas::agent::{self, Shot};
use serde_json::{Value, json};

use super::*;
use crate::features::session::SessionView;
use crate::features::session::agent_window::AgentWindowEvent;
use crate::shared::i18n::t;

const AGENT_SUBTITLE: &str = "sees and draws on this canvas";
pub(super) use crate::features::session::floating_agent::{AGENT_W, FloatingAgent};

/// The variable naming the canvas an agent works on.
pub const AGENT_ENV: &str = "GENTLE_CANVAS_FILE";
const SOURCE: &str = include_str!("gentle-canvas.ts");
/// How often an open canvas looks for requests.
const POLL: Duration = Duration::from_millis(200);
/// The view assumed for a canvas never drawn yet (its tab not shown).
const UNSEEN_VIEW: (f32, f32) = (1200., 800.);

/// Writes the extension to the app's data folder; its path, or `None` when
/// it can't be written.
pub fn install_extension() -> Option<PathBuf> {
    let path = crate::shared::data_dir::app()?
        .join("extensions")
        .join("gentle-canvas.ts");
    crate::features::genui::write_if_changed(&path, SOURCE)?;
    Some(path)
}

/// Requests waiting beside the canvas at `canvas`, oldest first, each read
/// and removed.
fn take_requests(canvas: &Path) -> Vec<(PathBuf, Result<Value, String>)> {
    let Ok(entries) = std::fs::read_dir(canvas.with_extension("agent")) else {
        return Vec::new();
    };
    let mut requests: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".req.json"))
        .collect();
    requests.sort();
    requests
        .into_iter()
        .map(|path| {
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
            let _ = std::fs::remove_file(&path);
            (path, parsed)
        })
        .collect()
}

struct Answer {
    request: PathBuf,
    json: Value,
    shot: Option<Shot>,
}

/// Writes `answer` beside its request: `<id>.res.json`, and `<id>.png` for a
/// picture (named in the JSON as `image`).
fn write_answer(answer: Answer) {
    let request = answer.request.to_string_lossy();
    let base = request.trim_end_matches(".req.json");
    let mut json = answer.json;
    if let Some(shot) = answer.shot {
        let png = crate::shared::backdrop::preview::rasterize_at(
            &shot.svg,
            (shot.width, shot.height),
            shot.scale,
        )
        .and_then(|pixmap| pixmap.encode_png().map_err(|e| e.to_string()));
        let image = format!("{base}.png");
        json = match png.map(|png| std::fs::write(&image, png).map_err(|e| e.to_string())) {
            Ok(Ok(())) => {
                json["image"] = image.into();
                json
            }
            Ok(Err(e)) | Err(e) => json!({ "ok": false, "error": format!("no picture: {e}") }),
        };
    }
    // Renamed into place: the agent never reads half an answer.
    let tmp = format!("{base}.res.tmp");
    if std::fs::write(&tmp, json.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, format!("{base}.res.json"));
    }
}

impl CanvasView {
    /// Answers the agent's requests for as long as the canvas is open.
    pub(super) fn watch_agent(canvas: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let file = canvas.clone();
                let requests = cx
                    .background_executor()
                    .spawn(async move { take_requests(&file) })
                    .await;
                if requests.is_empty() {
                    continue;
                }
                let Ok(answers) = this.update(cx, |this, cx| {
                    requests
                        .into_iter()
                        .map(|(request, parsed)| this.answer(request, parsed, cx))
                        .collect::<Vec<_>>()
                }) else {
                    return;
                };
                cx.background_executor()
                    .spawn(async move { answers.into_iter().for_each(write_answer) })
                    .await;
            }
        })
    }

    fn answer(
        &mut self,
        request: PathBuf,
        parsed: Result<Value, String>,
        cx: &mut Context<Self>,
    ) -> Answer {
        let req = match parsed {
            Ok(req) => req,
            Err(error) => {
                return Answer {
                    request,
                    json: json!({ "ok": false, "error": format!("unreadable request: {error}") }),
                    shot: None,
                };
            }
        };
        let (w, h) = match self.size() {
            (w, h) if w >= 1. && h >= 1. => (w, h),
            _ => UNSEEN_VIEW,
        };
        let view = self.doc.camera.visible(w, h);
        let before = (req["action"] == "edit").then(|| self.doc.shapes.clone());
        let response = agent::handle(&mut self.doc, view, paint::light(), &req);
        if response.changed {
            if let Some(before) = before {
                self.history.record(before);
            }
            self.touched_all(cx);
        }
        if let Some(area) = response.show {
            self.doc.camera = Camera::fitting(&area, w, h, 64.);
            self.camera_moved(cx);
        }
        Answer {
            request,
            json: response.json,
            shot: response.shot,
        }
    }
}

impl CanvasView {
    /// The folder the agent works in; the window sets the pane's.
    pub fn set_cwd(&mut self, cwd: PathBuf) {
        self.cwd = cwd;
    }

    /// The floating agent, once it has been opened.
    pub fn agent_session(&self) -> Option<Entity<SessionView>> {
        self.agent.as_ref().map(|agent| agent.session.clone())
    }

    /// An agent over the canvas whose backend never starts.
    #[cfg(all(test, unix))]
    pub(in crate::features) fn test_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SessionView> {
        let session = cx.new(|cx| SessionView::new(self.cwd.clone(), None, window, cx, false));
        self.agent = Some(FloatingAgent::new(session.clone(), false));
        session
    }

    /// The conversation to resume when the agent opens (saved with the pane).
    pub fn resume_agent(&mut self, session: PathBuf) {
        self.agent_resume = Some(session);
    }

    /// Opens the agent over the canvas (starting it the first time), or
    /// hides it; hidden, it keeps working.
    pub(super) fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.agent {
            Some(agent) if agent.popped() => {
                agent.raise_window(cx);
                return;
            }
            Some(agent) if agent.shown => {
                agent.shown = false;
                window.focus(&self.focus, cx);
            }
            Some(agent) => {
                agent.shown = true;
                agent.focus(window, cx);
            }
            None => {
                let (cwd, canvas) = (self.cwd.clone(), self.path.clone());
                let resume = self.agent_resume.take();
                let session = cx.new(|cx| {
                    let mut session = SessionView::new(cwd, None, window, cx, false);
                    session.set_canvas(canvas);
                    if let Some(path) = resume {
                        session.resume_when_ready(path, cx);
                    }
                    session.ensure_started(window, cx);
                    session
                });
                let agent = FloatingAgent::new(session, true);
                agent.focus(window, cx);
                cx.emit(CanvasEvent::AgentStarted(agent.session.clone()));
                self.agent = Some(agent);
            }
        }
        cx.notify();
    }

    /// Reveal the already running conversation without creating an agent.
    pub(in crate::features) fn reveal_existing_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(agent) = &self.agent {
            if agent.popped() {
                agent.raise_window(cx);
            } else if agent.shown {
                agent.focus(window, cx);
            } else {
                self.toggle_agent(window, cx);
            }
        }
    }

    fn pop_out_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(agent) = &mut self.agent {
            agent.pop_out(
                t(AGENT_SUBTITLE),
                window,
                cx,
                |this, event, window, cx| match event {
                    AgentWindowEvent::Dock => {
                        if let Some(agent) = &mut this.agent {
                            agent.docked(window, cx);
                            cx.notify();
                        }
                    }
                    AgentWindowEvent::End => this.close_agent(window, cx),
                },
            );
            cx.notify();
        }
    }

    /// Ends the agent: its backend stops; the next one starts fresh.
    fn close_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(agent) = self.agent.take() {
            agent.close_window(cx);
            agent.session.read(cx).shutdown_backend();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn agent_shown(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| a.shown)
    }

    pub(super) fn agent_visible(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| a.shown || a.popped())
    }

    /// The agent's card, floating at the right of the page.
    pub(super) fn agent_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.agent.as_ref().filter(|a| a.shown)?;
        Some(
            agent
                .card(
                    [
                        "canvas-agent-card",
                        "canvas-agent-hide",
                        "canvas-agent-pop-out",
                        "canvas-agent-close",
                    ],
                    t(AGENT_SUBTITLE),
                    cx.listener(|this, _, window, cx| this.toggle_agent(window, cx)),
                    cx.listener(|this, _, window, cx| this.pop_out_agent(window, cx)),
                    cx.listener(|this, _, window, cx| this.close_agent(window, cx)),
                    cx,
                )
                .absolute()
                .top_3()
                .right_3()
                .bottom(px(84.))
                .w(px(AGENT_W))
                .into_any_element(),
        )
    }
}
