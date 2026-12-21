//! Floating web pages and the title bar's instance tray. What an agent opens
//! (a dev server's URL, the design canvas, `gentle-open`) starts hidden in the
//! tray, so the window never rearranges on its own; the user looks at it from
//! the tray's circle. What the user opens (`/web`) shows at once. A hidden
//! page costs nothing: it has no native view. Simulators and emulators have
//! their own panel (`features::devices`).

use super::*;
use crate::features::browser::{
    BrowserEvent, BrowserPanel, CanvasNotice, WebSurface, card_layout, external, set_card_layout,
};
use crate::features::palette::{BrowserCard, CardCommand};
use crate::shared::floating;
use gentle_core::browser::CardLayout;
use gentle_core::web::same_page;
use gentle_core::workspaces::layout::{DockOverlay, WidthAllocation};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::{ActiveTheme as _, Selectable};

/// One web page, shown (floating, or docked in the window's right column) or
/// kept in the tray.
pub(super) struct Stage {
    id: u64,
    panel: Entity<BrowserPanel>,
    shown: bool,
    /// The agent pane that opened it, named in the tray.
    origin: Option<PaneId>,
    /// What the tray last drew for it: title and address. The page's own
    /// redraws only redraw the window when this changes.
    summary: (String, String),
    _subscriptions: [Subscription; 2],
}

impl Stage {
    fn docked(&self, cx: &App) -> bool {
        self.panel.read(cx).mode() == floating::Mode::Docked
    }

    fn in_page(&self, cx: &App) -> bool {
        self.shown && !self.panel.read(cx).is_popped()
    }

    /// The floating card, while shown.
    pub(super) fn element(&self, cx: &App) -> Option<AnyElement> {
        (self.in_page(cx) && !self.docked(cx) && !self.panel.read(cx).responsive_suspended())
            .then(|| self.panel.clone().into_any_element())
    }

    /// The card in the docked column, while shown.
    pub(super) fn docked_element(&self, cx: &App) -> Option<AnyElement> {
        (self.in_page(cx) && self.docked(cx)).then(|| self.panel.clone().into_any_element())
    }

    fn set_shown(&mut self, shown: bool, cx: &mut App) {
        self.shown = shown;
        self.panel.update(cx, |panel, cx| {
            if shown {
                panel.request_attention();
                panel.show(cx)
            } else {
                panel.hide(cx)
            }
        });
    }

    /// What the tray shows for it: title and address.
    fn summary(panel: &Entity<BrowserPanel>, cx: &App) -> (String, String) {
        let panel = panel.read(cx);
        (panel.title(), address(panel.url()))
    }
}

/// A URL without its scheme, for status lines.
#[derive(Clone, Copy)]
enum BrowserPage {
    Card(u64),
    Tab(PaneId),
}

fn address(url: &str) -> String {
    url.trim_start_matches("http://")
        .trim_start_matches("https://")
        .to_string()
}

impl Workspace {
    // ── Opening ─────────────────────────────────────────────────────────────

    /// The card already showing `url` ([`same_page`]), whoever opened it:
    /// one page never gets two cards.
    fn stage_for(&self, url: &str, cx: &App) -> Option<(u64, Entity<BrowserPanel>)> {
        self.stages
            .iter()
            .find(|stage| same_page(stage.panel.read(cx).url(), url))
            .map(|stage| (stage.id, stage.panel.clone()))
    }

    /// Show a page in its own card. `reveal` is false for pages an agent
    /// opened (a dev server's URL, `gentle-open`): those wait in the tray. A
    /// page that is already open (the design canvas too) reuses its card;
    /// a web page reloads.
    pub(super) fn open_web(
        &mut self,
        url: String,
        origin: Option<PaneId>,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, entity)) = self.stage_for(&url, cx) {
            if !entity.read(cx).is_design() {
                entity.update(cx, |panel, cx| panel.navigate(url, None, cx));
            }
            if reveal {
                self.set_stage_shown(id, true, window, cx);
            }
            return;
        }
        let panel = cx.new(|cx| BrowserPanel::new(url, None, cx));
        self.add_stage(panel, origin, reveal, window, cx);
    }

    /// A page an agent opened (`gentle-open`, a dev server's URL in a tool's
    /// output): in the tray, or in the browser outside the app when
    /// Configuration › Emulators › Browser says so. `once`: a URL picked out
    /// of a tool's output or a notice, which only opens outside the first
    /// time this window sees it.
    pub(super) fn open_agent_page(
        &mut self,
        url: String,
        origin: Option<PaneId>,
        once: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if external::agent_pages(cx).outside() {
            self.open_outside(url, once, cx);
        } else {
            self.open_web(url, origin, false, window, cx);
        }
    }

    /// New browser card: an empty page in a card of its own, shown at once.
    /// Every call opens another one; the agent sends it somewhere when asked
    /// from its Ask the agent field.
    pub(super) fn open_blank_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel =
            cx.new(|cx| BrowserPanel::new(gentle_core::web::BLANK_PAGE.to_string(), None, cx));
        self.add_stage(panel, None, true, window, cx);
    }

    /// A card's Ask the agent: the request goes, with the card's page and
    /// tab, to the agent that opened the card, else the active one; with no
    /// agent in the workspace, to a new agent tab. An unnamed card gets a
    /// name first, so the agent's `browser` tool keeps reaching it when
    /// other cards close and the numbers shift.
    fn ask_about_stage(
        &mut self,
        id: u64,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(stage) = self.stages.iter().find(|stage| stage.id == id) else {
            return;
        };
        let (panel, origin) = (stage.panel.clone(), stage.origin);
        if panel.read(cx).name().is_none() {
            panel.update(cx, |panel, cx| {
                panel.set_name(Some(format!("page-{id}")), cx)
            });
        }
        let tab = self.tab_label(BrowserPage::Card(id), cx);
        let Some(prompt) = gentle_core::web::page_request(&tab, panel.read(cx).url(), text) else {
            return;
        };
        let session = origin
            .and_then(|pane| self.panes.get(&pane))
            .and_then(|pane| pane.session.clone())
            .or_else(|| self.active_session());
        match session {
            Some(session) => session.update(cx, |s, cx| s.run_prompt(prompt, cx)),
            None => {
                if let Some(cwd) = self.active_cwd(cx) {
                    self.open_tab(PaneKind::Agent, cwd, Some(prompt), None, window, cx);
                }
            }
        }
    }

    fn open_outside(&mut self, url: String, once: bool, cx: &mut Context<Self>) {
        if !self.opened_outside.insert(url.clone()) && once {
            return;
        }
        external::open(&url, cx);
    }

    /// Gentle Design's canvas: kept in the tray when it opens, reloaded in
    /// place when it refreshes, removed when it stops. On **In my browser**
    /// each new open opens it in the browser outside the app (the page then
    /// reloads itself), a refresh opens nothing ([`opens_outside`]).
    pub(super) fn show_design_canvas(
        &mut self,
        canvas: CanvasNotice,
        origin: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let design = |stage: &Stage, cx: &App| {
            stage
                .panel
                .read(cx)
                .is_design()
                .then(|| stage.panel.clone())
        };
        let url = match &canvas {
            CanvasNotice::Stopped => {
                let ids: Vec<u64> = self
                    .stages
                    .iter()
                    .filter(|stage| design(stage, cx).is_some())
                    .map(|stage| stage.id)
                    .collect();
                for id in ids {
                    self.remove_stage(id, window, cx);
                }
                return;
            }
            CanvasNotice::Open { url, .. } | CanvasNotice::Reopen { url } => url.clone(),
        };
        // The design card, or a card already showing the canvas's page
        // (`gentle-open` of its URL), which becomes the design card.
        let card = self
            .stages
            .iter()
            .find_map(|stage| design(stage, cx))
            .or_else(|| self.stage_for(&url, cx).map(|(_, panel)| panel));
        let label = Some("Design canvas".to_string());
        match (card, canvas) {
            (Some(entity), CanvasNotice::Open { .. }) => {
                entity.update(cx, |panel, cx| panel.navigate(url, label, cx))
            }
            (None, canvas) if external::agent_pages(cx).outside() => {
                if opens_outside(&canvas)
                    && self.canvas_outside.opens(&url, std::time::Instant::now())
                {
                    self.opened_outside.insert(url.clone());
                    external::open(&url, cx);
                }
            }
            (None, CanvasNotice::Open { .. }) => {
                let panel = cx.new(|cx| BrowserPanel::new(url, label, cx));
                self.add_stage(panel, Some(origin), false, window, cx);
            }
            // Inside the app the card holds the page, or was closed on purpose.
            _ => {}
        }
    }

    fn add_stage(
        &mut self,
        panel: Entity<BrowserPanel>,
        origin: Option<PaneId>,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_stage;
        self.next_stage += 1;
        // The card's − hides it in the tray, its X closes it (as the tray's
        // X). Docking or floating a card lays the others out again.
        let subscriptions = [
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, event: &BrowserEvent, window, cx| match event {
                    BrowserEvent::Hide => this.set_stage_shown(id, false, window, cx),
                    BrowserEvent::Close => this.remove_stage(id, window, cx),
                    BrowserEvent::Ask(text) => this.ask_about_stage(id, text, window, cx),
                    BrowserEvent::Layout => {
                        this.tile_stages(window, cx);
                        cx.notify();
                    }
                },
            ),
            cx.observe(&panel, move |this, _, cx| this.stage_changed(id, cx)),
        ];
        let summary = Stage::summary(&panel, cx);
        let mut stage = Stage {
            id,
            panel,
            shown: false,
            origin,
            summary,
            _subscriptions: subscriptions,
        };
        stage.set_shown(shown, cx);
        self.stages.push(stage);
        if shown {
            self.tile_stages(window, cx);
        }
        cx.notify();
    }

    // ── Showing, hiding, closing ────────────────────────────────────────────

    /// Redraw the tray only when what it shows for this stage changed.
    fn stage_changed(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(stage) = self.stages.iter_mut().find(|stage| stage.id == id) else {
            return;
        };
        let summary = Stage::summary(&stage.panel, cx);
        if stage.summary != summary {
            stage.summary = summary;
            cx.notify();
        }
    }

    fn set_stage_shown(
        &mut self,
        id: u64,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(stage) = self.stages.iter_mut().find(|stage| stage.id == id) else {
            return;
        };
        if stage.panel.read(cx).is_popped() {
            stage.panel.update(cx, |panel, cx| {
                panel.raise_popup(cx);
            });
            return;
        }
        if stage.shown == shown {
            if shown && (stage.docked(cx) || stage.panel.read(cx).responsive_suspended()) {
                stage.panel.update(cx, |panel, _| panel.request_attention());
                cx.notify();
            }
            return;
        }
        stage.set_shown(shown, cx);
        self.tile_stages(window, cx);
        cx.notify();
    }

    fn hide_all_stages(&mut self, cx: &mut Context<Self>) {
        for stage in &mut self.stages {
            if stage.in_page(cx) {
                stage.set_shown(false, cx);
            }
        }
        cx.notify();
    }

    /// Close a page.
    fn remove_stage(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.stages.iter().position(|stage| stage.id == id) else {
            return;
        };
        let stage = self.stages.remove(index);
        stage.panel.update(cx, BrowserPanel::close_popup);
        if stage.shown {
            self.tile_stages(window, cx);
        }
        cx.notify();
    }

    /// The shown card with the keyboard (on the card or in its page), for
    /// the switcher's card commands.
    pub(super) fn focused_card(&self, window: &Window, cx: &App) -> Option<BrowserCard> {
        let stage = self
            .stages
            .iter()
            .find(|stage| stage.in_page(cx) && stage.panel.read(cx).has_keyboard(window, cx))?;
        let panel = stage.panel.read(cx);
        Some(BrowserCard {
            stage: stage.id,
            title: panel.title(),
            maximized: panel.is_maximized(),
            docked: stage.docked(cx),
        })
    }

    pub(super) fn refresh_stage_summaries(&mut self, cx: &App) {
        for stage in &mut self.stages {
            stage.summary = Stage::summary(&stage.panel, cx);
        }
    }

    pub(super) fn stage_title(&self, id: u64) -> Option<String> {
        self.stages
            .iter()
            .find(|stage| stage.id == id)
            .map(|stage| stage.summary.0.clone())
    }

    /// A switcher command for the card it was opened on.
    pub(super) fn run_card_command(
        &mut self,
        id: u64,
        command: CardCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self
            .stages
            .iter()
            .find(|stage| stage.id == id && stage.in_page(cx))
            .map(|stage| stage.panel.clone())
        else {
            return;
        };
        match command {
            CardCommand::Maximize => panel.update(cx, |panel, cx| panel.maximize(window, cx)),
            CardCommand::Restore => {
                panel.update(cx, |panel, cx| panel.restore(cx));
            }
            CardCommand::Hide => self.set_stage_shown(id, false, window, cx),
            CardCommand::Close => self.remove_stage(id, window, cx),
        }
    }

    // ── Agents driving pages (`gentle-browser`) ─────────────────────────────

    /// Answer a `gentle-browser` operation; the answer goes to `reply`, now
    /// or once the page did it.
    #[cfg(test)]
    pub fn browser_request(
        &mut self,
        op: serde_json::Value,
        reply: std::sync::mpsc::Sender<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browser_request_with_grant(op, None, reply, window, cx);
    }

    pub fn browser_request_with_grant(
        &mut self,
        op: serde_json::Value,
        manual_grant: Option<String>,
        reply: std::sync::mpsc::Sender<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gentle_core::browser::{Op, Profile, error, ok};
        use serde_json::json;
        let op = match serde_json::from_value::<Op>(op) {
            Ok(op) => op,
            Err(err) => {
                let _ = reply.send(error("bad_op", err.to_string()));
                return;
            }
        };
        let not_found = |tab: &str| {
            error(
                "not_found",
                format!("no page named \"{tab}\" is open (see `gentle-browser tabs`)"),
            )
        };
        match op {
            op @ (Op::BeginProcess { .. }
            | Op::RecordStep { .. }
            | Op::CaptureStep { .. }
            | Op::AnnotateStep { .. }) => {
                use crate::features::browser::manual;
                use gentle_core::browser::{
                    Target, capture_instruction, manual_target, validate_process_text,
                };
                use gentle_core::manual::Mark;

                let (name, tab) = match &op {
                    Op::BeginProcess { tab, .. } => ("begin_process", tab),
                    Op::RecordStep { tab, .. } => ("record_step", tab),
                    Op::CaptureStep { tab, .. } => ("capture_step", tab),
                    Op::AnnotateStep { tab, .. } => ("annotate_step", tab),
                    _ => unreachable!(),
                };
                let denied = move || {
                    error(
                        "not_paired",
                        format!("{name} requires the live paired browser tab"),
                    )
                };
                let Some((grant, pane, view, location, conversation)) =
                    manual_grant.and_then(|grant| {
                        let (pane, view) = self.named_browser_view(tab)?;
                        let location = self.pane_location(pane)?;
                        let conversation = view.read(cx).manual_conversation(pane, &grant, cx)?;
                        Some((grant, pane, view, location, conversation))
                    })
                else {
                    let _ = reply.send(denied());
                    return;
                };
                let surface = view.read(cx).panel().read(cx).surface().clone();
                if let Some(answer) = surface.read(cx).manual_browser_error() {
                    let _ = reply.send(answer);
                    return;
                }
                let (target, instruction, requested_process, strict) = match op {
                    Op::BeginProcess {
                        title, description, ..
                    } => {
                        let answer = view.update(cx, |view, cx| {
                            if let Err(message) = validate_process_text(&title, &description) {
                                return error("bad_op", message);
                            }
                            match view.manual_draft_mut().create_process(title, description) {
                                Some(id) => {
                                    cx.notify();
                                    ok(json!({"process_id":id}))
                                }
                                None => error(
                                    "bad_op",
                                    "This manual already has the maximum number of processes",
                                ),
                            }
                        });
                        let _ = reply.send(answer);
                        return;
                    }
                    Op::AnnotateStep {
                        step_id,
                        crop,
                        marks,
                        ..
                    } => {
                        let answer = view.update(cx, |view, cx| {
                            match view.manual_draft_mut().annotate_step(&step_id, crop, marks) {
                                Ok(true) => {
                                    cx.notify();
                                    ok(json!(step_id))
                                }
                                Ok(false) => {
                                    error("not_found", "no captured manual step matches step_id")
                                }
                                Err(message) => error("bad_op", message),
                            }
                        });
                        let _ = reply.send(answer);
                        return;
                    }
                    Op::RecordStep {
                        target,
                        instruction,
                        process_id,
                        ..
                    } => (Some(target), instruction, process_id, true),
                    Op::CaptureStep {
                        target,
                        instruction,
                        process_id,
                        ..
                    } => (target, instruction, process_id, false),
                    _ => unreachable!(),
                };
                let target = match if strict {
                    manual_target(&instruction, target.as_deref().unwrap_or_default()).map(Some)
                } else {
                    capture_instruction(&instruction).map(|_| target.as_deref().map(Target::parse))
                } {
                    Ok(target) => target,
                    Err(message) => {
                        let _ = reply.send(error("bad_op", message));
                        return;
                    }
                };
                let browser = view.read(cx);
                let draft = browser.manual_draft();
                let generation = browser.manual_generation();
                // An empty draft has no destination yet. Create the default only
                // on append, or reuse the sole process if another capture got there first.
                let destination = match (requested_process, draft.processes()) {
                    (Some(id), _) if draft.process(id).is_some() => Some(id),
                    (Some(_), _) => {
                        let _ =
                            reply.send(error("not_found", "no manual process matches process_id"));
                        return;
                    }
                    (None, []) => None,
                    (None, [process]) => Some(process.id),
                    (None, _) => {
                        let _ = reply.send(error(
                            "unsupported",
                            format!(
                                "{name} requires process_id when the manual has multiple processes"
                            ),
                        ));
                        return;
                    }
                };
                let external_identity =
                    surface.read(cx).external_page().map(|page| page.identity());
                cx.spawn_in(window, async move |workspace, cx| {
                    let inspect = |w: &Self, window: &mut Window, cx: &mut App| {
                        if w.pane_location(pane) != Some(location)
                            || w.browser_view(pane).as_ref() != Some(&view)
                            || view.read(cx).manual_conversation(pane, &grant, cx)
                                != Some(conversation)
                        {
                            return Err(denied());
                        }
                        let browser = view.read(cx);
                        let draft = browser.manual_draft();
                        if browser.manual_generation() != generation
                            || !destination.map_or_else(
                                || draft.processes().len() <= 1,
                                |id| draft.process(id).is_some(),
                            )
                        {
                            return Err(error("changed", "The manual draft or destination changed during capture"));
                        }
                        {
                            let surface = surface.read(cx);
                            if let Some(answer) = surface.manual_browser_error() {
                                return Err(answer);
                            }
                            if surface.external_page().map(|page| page.identity()) != external_identity {
                                return Err(manual::changed());
                            }
                            if external_identity.is_some() {
                                return surface.manual_placement(window).ok_or_else(manual::changed);
                            }
                        }
                        if w.current != location.0
                            || w.space().active != location.1
                            || w.overlay.is_some()
                            || w.floating_stages(cx) != 0
                            || window.has_active_dialog(cx)
                            || window.has_active_sheet(cx)
                            || cx.has_active_drag()
                            || crate::features::browser::popovers_open(cx)
                        {
                            return Err(manual::hidden(name));
                        }
                        surface
                            .read(cx)
                            .manual_placement(window)
                            .ok_or_else(|| manual::hidden(name))
                    };
                    let check = |cx: &mut AsyncWindowContext| {
                        workspace
                            .update_in(cx, |w, window, cx| inspect(w, window, cx))
                            .unwrap_or_else(|_| Err(denied()))
                    };
                    let targeted = target.is_some();
                    let capture = if strict {
                        manual::capture(
                            &surface,
                            target.expect("validated strict target"),
                            check,
                            cx,
                        )
                        .await
                        .map(|(placement, capture)| (placement, Some(capture), None, None))
                    } else {
                        manual::capture_before_action(&surface, target, check, cx)
                            .await
                            .map(|(placement, evidence, mark_skipped)| {
                                let (capture, context) = evidence.unzip();
                                (placement, capture, context, mark_skipped)
                            })
                    };
                    let answer = match capture {
                        Ok((placement, capture, context, mark_skipped)) => workspace
                            .update_in(cx, |w, window, cx| match inspect(w, window, cx) {
                                Ok(now) if !strict || now == placement => {
                                    let instruction = instruction.trim().to_owned();
                                    view.update(cx, |view, cx| {
                                        let answer = if strict {
                                            let id = view.append_manual_step(
                                                destination,
                                                instruction,
                                                capture.expect("strict capture"),
                                            );
                                            ok(json!(id))
                                        } else {
                                            let evidence = (now == placement)
                                                .then(|| capture.zip(context))
                                                .flatten();
                                            let dimensions = evidence.as_ref().map(|(capture, _)| capture.dimensions);
                                            let target_rect = evidence.as_ref().and_then(|(capture, _)| {
                                                match capture.marks.first() {
                                                    Some(Mark::Rect(rect)) => Some(*rect),
                                                    _ => None,
                                                }
                                            });
                                            let id = view.append_pending_capture(
                                                destination,
                                                instruction,
                                                evidence,
                                                &grant,
                                                conversation,
                                            );
                                            let mut reply = json!({"ok":id, "dimensions":dimensions, "target_rect":target_rect});
                                            if let Some(target_rect) = target_rect {
                                                reply["suggested_crop"] = json!(gentle_core::manual_browser::suggested_crop(target_rect));
                                            } else if targeted {
                                                reply["mark_skipped"] = json!(if now == placement {
                                                    mark_skipped.unwrap_or(manual::MarkSkipped::Changed)
                                                } else {
                                                    manual::MarkSkipped::Changed
                                                });
                                            }
                                            reply
                                        };
                                        cx.notify();
                                        answer
                                    })
                                }
                                Ok(_) => manual::changed(),
                                Err(answer) => answer,
                            })
                            .unwrap_or_else(|_| denied()),
                        Err(answer) => answer,
                    };
                    let _ = reply.send(answer);
                })
                .detach();
            }
            Op::Tabs => {
                let _ = reply.send(ok(json!({ "tabs": self.browser_tabs(cx) })));
            }
            Op::Open {
                name,
                url,
                profile,
                show,
                external,
            } => {
                if let Some(url) = &url
                    && !(url.starts_with("http://") || url.starts_with("https://"))
                {
                    let _ = reply.send(error("bad_url", "only http(s) pages open here"));
                    return;
                }
                let profile = profile.as_deref().map(Profile::parse);
                let found = name.as_deref().and_then(|name| self.find_stage(name, cx));
                let external_page = |closed: bool| {
                    found.as_ref().is_some_and(|(page, panel)| {
                        matches!(page, BrowserPage::Tab(_))
                            && panel
                                .read(cx)
                                .surface()
                                .read(cx)
                                .external_page()
                                .is_some_and(|page| closed || !page.is_closed())
                    })
                };
                if profile.is_some() && (external || external_page(true)) {
                    let _ = reply.send(error(
                        "unsupported",
                        "The external manual browser uses its own profile; omit profile from open.",
                    ));
                    return;
                }
                // A live external window takes the usual route below.
                if external && !external_page(false) {
                    let pane = match (&found, &name) {
                        (Some((BrowserPage::Tab(pane), _)), _) => Some(*pane),
                        (None, None) => None,
                        _ => {
                            let _ = reply.send(error(
                                "bad_op",
                                "external opens in a new browser tab or a tab-<pane id> from tabs; omit name or use one",
                            ));
                            return;
                        }
                    };
                    self.open_external_browser(pane, url, show, reply, window, cx);
                    return;
                }
                // No page by that name, but one already shows the URL (the
                // design canvas, a `gentle-open` page): the agent takes that
                // card instead of opening a second one on the same page.
                let same = match (&found, &url) {
                    (None, Some(url)) => self.stage_for(url, cx),
                    _ => None,
                };
                let mut external_url = None;
                let (id, panel) = match (found, same) {
                    (Some((id, panel)), _) => {
                        panel.update(cx, |panel, cx| {
                            if let Some(profile) = profile {
                                panel.set_profile(profile, cx);
                            }
                            panel.set_driven(true, cx);
                            if let Some(url) = url
                                && !same_page(panel.url(), &url)
                            {
                                if panel.surface().read(cx).external_page().is_some() {
                                    external_url = Some(url);
                                } else {
                                    panel.navigate(url, None, cx);
                                }
                            }
                        });
                        (id, panel)
                    }
                    (None, Some((id, panel))) => {
                        panel.update(cx, |panel, cx| {
                            // A card another agent named keeps its name;
                            // the answer's `tab` says which it is.
                            if panel.name().is_none() {
                                panel.set_name(name.clone(), cx);
                            }
                            if let Some(profile) = profile {
                                panel.set_profile(profile, cx);
                            }
                            panel.set_driven(true, cx);
                        });
                        (BrowserPage::Card(id), panel)
                    }
                    (None, None) => {
                        let Some(url) = url else {
                            let _ = reply.send(error("bad_op", "open needs a URL for a new page"));
                            return;
                        };
                        let Some(root) = self.root() else {
                            let _ = reply.send(error("unavailable", t("Select a workspace")));
                            return;
                        };
                        let root = root.display().to_string();
                        let panel = cx.new(|cx| {
                            let mut panel = BrowserPanel::new(url, None, cx);
                            panel.set_name(name.clone(), cx);
                            panel.set_repository(Some(root));
                            panel.set_profile(profile.unwrap_or(Profile::Agent), cx);
                            panel.set_driven(true, cx);
                            panel
                        });
                        let id = self.next_stage;
                        self.add_stage(panel.clone(), None, show, window, cx);
                        (BrowserPage::Card(id), panel)
                    }
                };
                if show {
                    self.show_browser_page(id, window, cx);
                }
                let tab = self.tab_label(id, cx);
                let surface = panel.read(cx).surface().clone();
                cx.spawn_in(window, async move |_, cx| {
                    let mut answer =
                        crate::features::browser::automation::opened(surface, external_url, cx)
                            .await;
                    if let Some(state) = answer.get_mut("ok") {
                        state["tab"] = json!(tab);
                    }
                    let _ = reply.send(answer);
                })
                .detach();
            }
            other => {
                let tab = other.tab().unwrap_or_default().to_string();
                let stage = self.find_stage(&tab, cx);
                let pair = if let Op::Act {
                    action,
                    step_id: Some(step_id),
                    ..
                } = &other
                {
                    if !action.pairs_manual_step() {
                        let _ = reply.send(error(
                            "bad_op",
                            "step_id requires click, fill, press, select, check or uncheck",
                        ));
                        return;
                    }
                    let live_pair = manual_grant.and_then(|grant| {
                        let (BrowserPage::Tab(pane), _) = stage.as_ref()? else {
                            return None;
                        };
                        let view = self.browser_view(*pane)?;
                        let conversation = view.read(cx).manual_conversation(*pane, &grant, cx)?;
                        Some((*pane, view, grant, conversation))
                    });
                    let Some((pane, view, grant, conversation)) = live_pair else {
                        let _ = reply.send(error(
                            "not_paired",
                            "act with step_id requires the live paired browser tab",
                        ));
                        return;
                    };
                    let surface = view.read(cx).panel().read(cx).surface().read(cx);
                    if let Some(answer) = surface.manual_browser_error() {
                        let _ = reply.send(answer);
                        return;
                    }
                    let Some(context) = view.update(cx, |view, _| {
                        view.take_pending_capture(step_id, &grant, conversation)
                    }) else {
                        let _ = reply
                            .send(error("not_found", "no pending manual step matches step_id"));
                        return;
                    };
                    let generation = view.read(cx).manual_generation();
                    Some((
                        pane,
                        view,
                        grant,
                        conversation,
                        step_id.clone(),
                        context,
                        generation,
                    ))
                } else {
                    None
                };
                let Some((id, panel)) = stage else {
                    let _ = reply.send(not_found(&tab));
                    return;
                };
                match other {
                    Op::Close { .. } => {
                        match id {
                            BrowserPage::Card(id) => self.remove_stage(id, window, cx),
                            BrowserPage::Tab(id) => {
                                if let Some((space, index)) = self.pane_location(id) {
                                    let dirty = self.browser_view(id).is_some_and(|browser| {
                                        browser.read(cx).manual_draft().is_dirty()
                                    });
                                    self.close_tab_in_space(space, index, window, cx);
                                    if dirty {
                                        let _ = reply.send(error(
                                            "confirmation_required",
                                            crate::features::browser::manual_editor::UNSAVED_MESSAGE,
                                        ));
                                        return;
                                    }
                                }
                            }
                        }
                        let _ = reply.send(ok(json!({ "closed": tab })));
                    }
                    Op::Release { .. } => {
                        if panel
                            .read(cx)
                            .surface()
                            .read(cx)
                            .external_page()
                            .is_some_and(|page| page.is_closed())
                        {
                            let _ = reply
                                .send(error("closed", crate::features::browser::chrome::CLOSED));
                            return;
                        }
                        panel.update(cx, |panel, cx| panel.set_driven(false, cx));
                        let _ = reply.send(ok(json!({ "released": tab })));
                    }
                    op => {
                        if op.drives() {
                            panel.update(cx, |panel, cx| panel.set_driven(true, cx));
                        }
                        // The user picks on a page they can see.
                        if matches!(op, Op::Pick { .. }) {
                            self.show_browser_page(id, window, cx);
                        }
                        let surface = panel.read(cx).surface().clone();
                        let weak = panel.downgrade();
                        cx.spawn_in(window, async move |workspace, cx| {
                            let mut paired = false;
                            let mut answer = crate::features::browser::automation::run(
                                op,
                                surface,
                                pair.as_ref().and_then(|pair| pair.5.as_ref()),
                                &mut paired,
                                cx,
                            )
                            .await;
                            if let Some((pane, view, grant, conversation, step_id, _, generation)) =
                                pair
                            {
                                let still_paired = paired
                                    && workspace
                                        .update(cx, |w, cx| {
                                            w.browser_view(pane).as_ref() == Some(&view)
                                                && view
                                                    .read(cx)
                                                    .manual_conversation(pane, &grant, cx)
                                                    == Some(conversation)
                                        })
                                        .unwrap_or(false);
                                paired = view.update(cx, |view, cx| {
                                    let confirmed =
                                        view.finish_manual_step(&step_id, generation, still_paired);
                                    if confirmed {
                                        cx.notify();
                                    }
                                    confirmed
                                });
                                if let Some(result) = answer.get_mut("ok") {
                                    result["step"] = json!({ "id": step_id, "paired": paired });
                                }
                            }
                            // The header follows where the agent took the page
                            // (a page between loads reports no web address).
                            if let Some(url) = answer["ok"]["url"].as_str()
                                && gentle_core::web_browsers::is_web_url(url)
                            {
                                let url = url.to_string();
                                let _ = weak.update(cx, |panel, cx| panel.set_url(url, cx));
                            }
                            let _ = reply.send(answer);
                        })
                        .detach();
                    }
                }
            }
        }
    }

    /// `open` with `external`: the dedicated external Chrome window in browser
    /// tab `pane`, or in a new one, without a paired chat or manual editor.
    /// Answers with the tab's name once attached; a new tab that failed goes
    /// away. `show: false` leaves the current tab in front.
    fn open_external_browser(
        &mut self,
        pane: Option<PaneId>,
        url: Option<String>,
        show: bool,
        reply: std::sync::mpsc::Sender<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gentle_core::browser::{error, ok};
        let created = pane.is_none();
        let previous = self.current_space().and_then(|space| space.previous);
        let pane = match pane {
            Some(pane) => {
                if show {
                    self.show_browser_page(BrowserPage::Tab(pane), window, cx);
                }
                pane
            }
            None => {
                let Some(root) = self.root().map(Path::to_path_buf) else {
                    let _ = reply.send(error("unavailable", t("Select a workspace")));
                    return;
                };
                // A card's name wins over `tab-N`: skip the ids cards already
                // use, so the answered name reaches this tab. The new pane
                // takes the next id.
                while self.stages.iter().any(|stage| {
                    stage.panel.read(cx).name() == Some(&BrowserView::tab_name(self.next_id + 1))
                }) {
                    self.alloc_id();
                }
                let Some(pane) = self.new_pane(PaneKind::Browser, root, None, None, window, cx)
                else {
                    let _ = reply.send(error("unavailable", "Browser tabs are not available"));
                    return;
                };
                // Hidden, it joins behind the tab in front (the only tab is in front).
                if show || self.space().tabs.is_empty() {
                    self.push_pane_tab(pane, window, cx);
                } else {
                    self.append_pane_tab(self.current, pane);
                    self.schedule_save(cx);
                    cx.notify();
                }
                pane
            }
        };
        let Some(view) = self.browser_view(pane) else {
            let _ = reply.send(error("unavailable", "Browser tabs are not available"));
            return;
        };
        if view.read(cx).external_starting() {
            let _ = reply.send(error(
                "unavailable",
                "The external browser is still starting",
            ));
            return;
        }
        let tab = BrowserView::tab_name(pane);
        let workspace = cx.weak_entity();
        view.update(cx, |view, cx| {
            let url = url.unwrap_or_else(|| view.panel().read(cx).url().to_owned());
            view.launch_external(url, window, cx, move |view, result, window, cx| {
                let answer = match result {
                    Ok(()) => {
                        let panel = view.read(cx).panel().clone();
                        panel.update(cx, |panel, cx| panel.set_driven(true, cx));
                        let url = panel.read(cx).surface().read(cx).url().to_owned();
                        ok(serde_json::json!({ "tab": tab, "url": url }))
                    }
                    Err(failure) => {
                        if created {
                            let _ = workspace.update(cx, |w, cx| {
                                if let Some((space, index)) = w.pane_location(pane) {
                                    // It never held anything: no reopen
                                    // history, notice or last-tab rule, and
                                    // the tab shown before it stays so.
                                    w.close_built_tab(space, index, false, false, window, cx);
                                    w.spaces[space].previous = previous;
                                }
                            });
                        }
                        error(
                            "unavailable",
                            failure.render_in(gentle_core::i18n::Language::English),
                        )
                    }
                };
                let _ = reply.send(answer);
            });
        });
    }

    fn show_browser_page(
        &mut self,
        page: BrowserPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match page {
            BrowserPage::Card(id) => self.set_stage_shown(id, true, window, cx),
            BrowserPage::Tab(id) => {
                let raised = self.browser_view(id).is_some_and(|view| {
                    let panel = view.read(cx).panel().clone();
                    panel.update(cx, |panel, cx| panel.raise_popup(cx))
                });
                if !raised {
                    self.reveal_pane(id, window, cx);
                }
            }
        }
    }

    /// A workspace browser tab, or a card by name or number.
    fn find_stage(&self, tab: &str, cx: &App) -> Option<(BrowserPage, Entity<BrowserPanel>)> {
        let tab = tab.trim();
        // A card's name wins, as before browser tabs existed, so a card an
        // agent named `tab-N` keeps it when browser tab N opens.
        if let Some(stage) = self
            .stages
            .iter()
            .find(|stage| stage.panel.read(cx).name() == Some(tab))
        {
            return Some((BrowserPage::Card(stage.id), stage.panel.clone()));
        }
        if let Some((id, view)) = self.named_browser_view(tab) {
            return Some((BrowserPage::Tab(id), view.read(cx).panel().clone()));
        }
        let n: usize = tab.parse().ok()?;
        let stage = self.stages.get(n.checked_sub(1)?)?;
        Some((BrowserPage::Card(stage.id), stage.panel.clone()))
    }

    /// Whether `url` is on a design canvas this window shows, in a card or
    /// opened outside the app (same root, which holds the canvas's token).
    pub(super) fn shows_design_canvas(&self, url: &str, cx: &App) -> bool {
        self.stages
            .iter()
            .map(|stage| stage.panel.read(cx))
            .filter(|panel| panel.is_design())
            .map(|panel| panel.url())
            .chain(self.canvas_outside.last_url())
            .filter_map(gentle_core::web::page_root)
            .any(|root| url.starts_with(root))
    }

    fn named_browser_view(&self, name: &str) -> Option<(PaneId, Entity<BrowserView>)> {
        let id = name.strip_prefix("tab-")?.parse().ok()?;
        (name == BrowserView::tab_name(id)).then_some(())?;
        Some((id, self.browser_view(id)?))
    }

    /// What `gentle-browser` calls a page.
    fn tab_label(&self, page: BrowserPage, cx: &App) -> String {
        let id = match page {
            BrowserPage::Tab(id) => return BrowserView::tab_name(id),
            BrowserPage::Card(id) => id,
        };
        let Some(index) = self.stages.iter().position(|stage| stage.id == id) else {
            return String::new();
        };
        self.stages[index]
            .panel
            .read(cx)
            .name()
            // When a card already used a name now reserved by a live pane,
            // keep the card addressable by its number instead.
            .filter(|name| self.named_browser_view(name).is_none())
            .map_or_else(|| (index + 1).to_string(), str::to_string)
    }

    fn browser_tabs(&self, cx: &App) -> Vec<serde_json::Value> {
        let entry = |page, panel: &BrowserPanel, shown| {
            serde_json::json!({
                "tab": self.tab_label(page, cx),
                "url": panel.url(),
                "title": panel.protocol_title(),
                "shown": shown,
                "driven": panel.is_driven(),
                "profile": panel.profile(cx).key(),
            })
        };
        let cards = self.stages.iter().map(|stage| {
            entry(
                BrowserPage::Card(stage.id),
                stage.panel.read(cx),
                stage.shown,
            )
        });
        let tabs = self
            .spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(Tab::leaves)
            .filter_map(|id| {
                let view = self.browser_view(id)?;
                let shown = self.tab().is_some_and(|tab| tab.state.contains(&id))
                    || view.read(cx).panel().read(cx).is_popped();
                Some(entry(
                    BrowserPage::Tab(id),
                    view.read(cx).panel().read(cx),
                    shown,
                ))
            });
        cards.chain(tabs).collect()
    }

    /// Hide displaced native views without dropping their contents. Only
    /// the selected automatic card is mounted over the workspace row.
    pub(super) fn apply_dock_placement(
        &self,
        covered: bool,
        layout: WidthAllocation,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let browser_overlay = (layout.overlay == Some(DockOverlay::Browser))
            .then(|| self.latest_docked_stage(cx))
            .flatten();
        for stage in &self.stages {
            if !stage.in_page(cx) {
                continue;
            }
            let suspended = if stage.docked(cx) {
                layout.browser.width == 0. && browser_overlay.is_none_or(|s| s.id != stage.id)
            } else {
                layout.overlay.is_some()
            };
            stage.panel.update(cx, |panel, cx| {
                panel.set_card_placement(covered, suspended, cx);
            });
        }
        self.devices.update(cx, |panel, cx| {
            let overlay = layout.overlay == Some(DockOverlay::Devices);
            let suspended = panel.visible()
                && match panel.mode() {
                    floating::Mode::Docked => layout.devices.width == 0. && !overlay,
                    floating::Mode::Floating => layout.overlay.is_some(),
                };
            panel.set_placement(covered, suspended, overlay, cx);
        });
        browser_overlay.and_then(|stage| stage.docked_element(cx))
    }

    /// Tell agent panes whether their web views (an expanded HTML surface)
    /// may show: only those in the shown tab, with nothing over them. Only
    /// changes reach the panes, so hidden tabs aren't touched every frame.
    /// A screen or dialog still covers all native views. A responsive dock
    /// overlay only clips Browser tab surfaces, which are returned here so the
    /// overlay can place them using its measured bounds.
    pub(super) fn sync_web_views(
        &mut self,
        covered: bool,
        automatic_overlay: bool,
        has_overlay_card: bool,
        window: &Window,
        cx: &mut App,
    ) -> Vec<Entity<WebSurface>> {
        let mut browser_surfaces = Vec::new();
        let in_tab: std::collections::HashSet<PaneId> = self
            .tab()
            .map(|tab| tab.leaves().into_iter().collect())
            .unwrap_or_default();
        let other_views_covered = covered || automatic_overlay;
        for (id, pane) in &self.panes {
            if let Some(browser) = self.browser_view(*id) {
                let shown = in_tab.contains(id);
                browser.update(cx, |view, cx| view.set_shown(shown, covered, cx));
                let panel = browser.read(cx).panel().read(cx);
                if panel.is_popped() {
                    continue;
                }
                let surface = panel.surface().clone();
                if shown && has_overlay_card {
                    browser_surfaces.push(surface);
                } else {
                    surface.update(cx, |surface, cx| surface.set_dock_overlay(None, window, cx));
                }
            }
            if pane.item.kind == PaneKind::Tower
                && let Ok(tower) = pane.item.view.clone().downcast::<TowerView>()
            {
                let shown = in_tab.contains(id);
                tower.update(cx, |tower, cx| {
                    tower.set_shown(shown, other_views_covered, cx)
                });
            }
        }
        let shown: std::collections::HashSet<PaneId> = if other_views_covered {
            Default::default()
        } else {
            in_tab
                .into_iter()
                .filter(|id| self.panes.get(id).is_some_and(|p| p.session.is_some()))
                .collect()
        };
        if shown == self.web_shown {
            return browser_surfaces;
        }
        for (id, pane) in &self.panes {
            let Some(session) = &pane.session else {
                continue;
            };
            let on = shown.contains(id);
            if on != self.web_shown.contains(id) {
                session.update(cx, |session, cx| session.set_web_shown(on, cx));
            }
        }
        self.web_shown = shown;
        browser_surfaces
    }

    /// Shown cards floating over the window (docked ones are in its column).
    pub(super) fn floating_stages(&self, cx: &App) -> usize {
        self.stages
            .iter()
            .filter(|stage| stage.in_page(cx) && !stage.docked(cx))
            .count()
    }

    /// Dock the shown floating stages at the bottom-right
    /// ([`floating::docked`]): side by side at their natural size (the size
    /// the user last gave a card), shrunk together when they don't fit in the
    /// part of the window they may take, wrapped into rows past that. Cards
    /// stay draggable and resizable afterwards.
    pub(super) fn tile_stages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown: Vec<&Stage> = self
            .stages
            .iter()
            .filter(|stage| stage.in_page(cx) && !stage.docked(cx))
            .collect();
        let frame = crate::features::browser::opening_frame(cx);
        let sizes: Vec<(f32, f32)> = shown.iter().map(|_| (frame.w, frame.h)).collect();
        let size = window.viewport_size();
        let title_bar = f32::from(rems(floating::TITLE_BAR / 16.).to_pixels(window.rem_size()));
        let frames = floating::docked(
            &sizes,
            (size.width.as_f32(), size.height.as_f32()),
            title_bar,
        );
        for (stage, frame) in shown.iter().zip(frames) {
            stage
                .panel
                .update(cx, |panel, cx| panel.set_frame(frame, cx));
        }
    }

    // ── The docked column ───────────────────────────────────────────────────

    pub(super) fn latest_manual_float(&self, cx: &App) -> Option<std::time::Instant> {
        let browser = self
            .stages
            .iter()
            .filter(|stage| stage.in_page(cx) && !stage.docked(cx))
            .map(|stage| stage.panel.read(cx).requested_at())
            .max();
        let devices = self.devices.read(cx);
        let device = if devices.visible() && devices.mode() == floating::Mode::Floating {
            devices.requested_at()
        } else {
            None
        };
        browser.max(device)
    }

    fn latest_docked_stage(&self, cx: &App) -> Option<&Stage> {
        self.stages
            .iter()
            .filter(|stage| stage.in_page(cx) && stage.docked(cx))
            .max_by_key(|stage| stage.panel.read(cx).requested_at())
    }

    pub(super) fn browser_dock_requested_at(&self, cx: &App) -> Option<std::time::Instant> {
        self.latest_docked_stage(cx)
            .map(|stage| stage.panel.read(cx).requested_at())
    }

    /// The docked cards share the column width allocated by the workspace.
    pub(super) fn render_browser_dock(
        &self,
        layout: gentle_core::workspaces::layout::WidthAllocation,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = layout.browser.width * scale;
        if width <= 0. {
            return None;
        }
        let cards: Vec<AnyElement> = self
            .stages
            .iter()
            .filter_map(|stage| stage.docked_element(cx))
            .collect();
        let room = layout.chat_width * scale + width;
        Some(
            div()
                .id("browser-dock")
                .relative()
                .flex_none()
                .h_full()
                .w(px(width))
                .ml(rems(
                    (layout.browser.gap - super::sidebar_motion::ROW_GAP) / 16.,
                ))
                .child(
                    v_flex().size_full().gap_1p5().children(
                        cards
                            .into_iter()
                            .map(|card| div().flex_1().min_h_0().child(card)),
                    ),
                )
                .child(floating::dock_divider(
                    "browser-dock-divider",
                    cx,
                    move |this, at, cx| {
                        this.browser_dock_drag = Some((at.x.as_f32(), width, room));
                        cx.notify();
                    },
                ))
                .into_any_element(),
        )
    }

    /// While the docked column's divider is dragged, a layer over the window
    /// follows the pointer; the width is saved when it is let go.
    pub(super) fn browser_dock_drag_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (start_x, start_width, room) = self.browser_dock_drag?;
        Some(floating::pointer_layer(
            CursorStyle::ResizeLeftRight,
            cx,
            "browser-dock-drag",
            move |_, at, cx| {
                // The column grows leftwards from the window's right edge.
                let asked = start_width + start_x - at.x.as_f32();
                if card_layout(cx).dock_width > start_width && asked >= start_width {
                    return;
                }
                let layout = CardLayout {
                    dock_width: floating::dock_width(asked, room),
                    ..card_layout(cx)
                };
                if layout != card_layout(cx) {
                    set_card_layout(layout, false, cx);
                    cx.notify();
                }
            },
            |this, cx| {
                this.browser_dock_drag = None;
                set_card_layout(card_layout(cx), true, cx);
                cx.notify();
            },
        ))
    }

    // ── The tray ────────────────────────────────────────────────────────────

    /// The title bar's circle: how many instances are open, colored by the
    /// one that most needs a look, and the list of them in a popover. Nothing
    /// while there are none.
    pub(super) fn render_tray(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.stages.is_empty() {
            return None;
        }
        let rows: Vec<TrayRow> = self
            .stages
            .iter()
            .map(|stage| {
                let (title, mut status) = stage.summary.clone();
                let panel = stage.panel.read(cx);
                let suspended = stage.shown && panel.responsive_suspended();
                if suspended {
                    status.push_str(" · ");
                    status.push_str(crate::shared::i18n::t("Suspended by layout"));
                }
                TrayRow {
                    id: stage.id,
                    design: panel.is_design(),
                    title,
                    status,
                    color: if stage.shown && !suspended {
                        ui::accent()
                    } else {
                        ui::faint()
                    },
                    source: stage
                        .origin
                        .map(|origin| self.pane_title(origin))
                        .unwrap_or_default(),
                    shown: stage.shown,
                }
            })
            .collect();
        let count = rows.len();
        let weak = cx.entity().downgrade();
        Some(
            div()
                // Clicks here are not title-bar drags.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Popover::new("instances")
                        .anchor(Anchor::TopRight)
                        .trigger(TrayTrigger { count, open: false })
                        .w(rems(380. / 16.))
                        .p_0()
                        .on_open_change(|open, window, cx| {
                            crate::features::browser::popover_open("instances", *open, window, cx)
                        })
                        .content(move |_, _, cx| {
                            ui::popover_in(
                                ElementId::Name("instances-in".into()),
                                tray_panel(rows.clone(), weak.clone(), cx),
                            )
                            .into_any_element()
                        }),
                )
                .into_any_element(),
        )
    }
}

/// What the tray shows for one stage, captured when the window draws.
#[derive(Clone)]
struct TrayRow {
    id: u64,
    design: bool,
    title: String,
    status: String,
    color: Hsla,
    /// The agent tab that opened it.
    source: SharedString,
    shown: bool,
}

fn tray_panel(
    rows: Vec<TrayRow>,
    workspace: WeakEntity<Workspace>,
    cx: &mut Context<PopoverState>,
) -> Div {
    let any_shown = rows.iter().any(|row| row.shown);
    let header = h_flex()
        .px_3()
        .pt_2p5()
        .pb_2()
        .gap_2()
        .child(
            div()
                .text_size(rems(13. / 16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ui::fg())
                .child(crate::shared::i18n::t("Pages")),
        )
        .child(div().flex_1())
        .when(any_shown, |d| {
            let workspace = workspace.clone();
            d.child(
                div()
                    .id("instances-hide-all")
                    .px_2()
                    .h(rems(24. / 16.))
                    .flex()
                    .items_center()
                    .rounded(rems(6. / 16.))
                    .text_size(rems(11.5 / 16.))
                    .text_color(ui::muted())
                    .cursor_pointer()
                    .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                    .child(crate::shared::i18n::t("Hide all"))
                    .on_click(move |_, _, cx| {
                        let _ = workspace.update(cx, |this, cx| this.hide_all_stages(cx));
                    }),
            )
        });
    let rows = rows.into_iter().map(|row| {
        let id = row.id;
        let icon = if row.design {
            IconName::Palette
        } else {
            IconName::Globe
        };
        let mut meta = row.source.to_string();
        if !meta.is_empty() {
            meta.push_str("  ·  ");
        }
        meta.push_str(&row.status);
        let open = workspace.clone();
        let toggle = workspace.clone();
        let close = workspace.clone();
        let shown = row.shown;
        h_flex()
            .id(("instance", id as usize))
            .w_full()
            .items_start()
            .gap_2p5()
            .px_2()
            .py_2()
            .rounded(rems(8. / 16.))
            .hover(|s| s.bg(ui::surface_hover()))
            .child(
                div()
                    .mt(px(1.))
                    .size(rems(22. / 16.))
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(rems(6. / 16.))
                    .bg(row.color.opacity(0.12))
                    .child(Icon::new(icon).xsmall().text_color(row.color)),
            )
            .child(
                // The row's text opens the card and closes the list.
                v_flex()
                    .id(("instance-open", id as usize))
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .cursor_pointer()
                    .on_click(cx.listener(move |state: &mut PopoverState, _, window, cx| {
                        state.dismiss(window, cx);
                        let _ =
                            open.update(cx, |this, cx| this.set_stage_shown(id, true, window, cx));
                    }))
                    .child(
                        div()
                            .text_size(rems(12.5 / 16.))
                            .truncate()
                            .text_color(if shown { ui::fg() } else { ui::muted() })
                            .child(row.title),
                    )
                    .child(
                        div()
                            .text_size(rems(11. / 16.))
                            .text_color(ui::faint())
                            .truncate()
                            .child(meta),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    .child(
                        Button::new(("instance-toggle", id as usize))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if shown {
                                IconName::EyeOff
                            } else {
                                IconName::Eye
                            }))
                            .tooltip(crate::shared::i18n::t(if shown { "Hide" } else { "Show" }))
                            .on_click(move |_, window, cx| {
                                let _ = toggle.update(cx, |this, cx| {
                                    this.set_stage_shown(id, !shown, window, cx)
                                });
                            }),
                    )
                    .child(
                        Button::new(("instance-close", id as usize))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::X))
                            .tooltip(crate::shared::i18n::t("Close"))
                            .on_click(move |_, window, cx| {
                                let _ =
                                    close.update(cx, |this, cx| this.remove_stage(id, window, cx));
                            }),
                    ),
            )
    });
    v_flex()
        .w_full()
        .font_family(cx.theme().font_family.clone())
        .child(header)
        .child(div().h(px(1.)).bg(ui::border()))
        .child(
            v_flex()
                .id("instances-list")
                .max_h(rems(420. / 16.))
                .overflow_y_scroll()
                .px_1()
                .py_1()
                .children(rows),
        )
}

/// The circle in the title bar, with a badge counting the pages.
#[derive(IntoElement)]
struct TrayTrigger {
    count: usize,
    open: bool,
}

impl Selectable for TrayTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for TrayTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id("instances-tray")
            .relative()
            .size(rems(28. / 16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(ui::fg())
            .hover(|s| s.bg(ui::surface_hover()))
            .when(self.open, |d| d.bg(ui::surface_hover()))
            .when(!self.open, |d| {
                d.tooltip(|window, cx| {
                    Tooltip::new(crate::shared::i18n::t("Pages agents opened")).build(window, cx)
                })
            })
            .child(Icon::new(IconName::Globe).small())
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(1.))
                    .h(rems(13. / 16.))
                    .min_w(rems(13. / 16.))
                    .px(rems(3. / 16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(ui::petal())
                    .text_color(ui::well().opacity(1.))
                    .text_size(rems(9. / 16.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(relative(1.))
                    .child(self.count.to_string()),
            )
    }
}

/// Whether a canvas notice opens the canvas in the browser outside the app:
/// every new open does, even at a URL shown before (Gentle Shell reports
/// `open` only while no page shows the canvas); a refresh reloads the page
/// already showing it, and a stop closes nothing out there.
fn opens_outside(canvas: &CanvasNotice) -> bool {
    matches!(
        canvas,
        CanvasNotice::Open {
            refreshed: false,
            ..
        } | CanvasNotice::Reopen { .. }
    )
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashMap;

    use gpui_kit::component::input::InputState;
    use gpui_kit::{App, AppContext as _, Entity, Task, TestAppContext, Window, WindowOptions};

    use super::super::{DevicePanel, Invisible, Music, Notices, Space, Workspace};
    use crate::features::browser::CanvasNotice;
    use crate::features::workspaces::TabLayout;

    const CANVAS: &str = "http://127.0.0.1:59156/fGw3aH90fb17vXLE/";

    /// A bare workspace in a test window; pages open with "Open pages" never
    /// chosen (settings.json without `agentPages`).
    pub(in crate::features::workspace) fn with_workspace(
        cx: &mut TestAppContext,
        test: impl FnOnce(&Entity<Workspace>, &mut Window, &mut App),
    ) {
        cx.update(gpui_kit::init);
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Invisible))
            })
            .unwrap();
        cx.update(|cx| {
            handle.update(cx, |_, window, cx| {
                let root = std::env::temp_dir();
                let workspace = cx.new(|cx| Workspace {
                    choosing_workspace: false,
                    spaces: vec![Space::new("Pages".into(), root)],
                    groups: Vec::new(),
                    current: 0,
                    panes: HashMap::new(),
                    agent_worktrees: HashMap::new(),
                    next_id: 1,
                    overlay: None,
                    web_shown: Default::default(),
                    sidebar: None,
                    sidebar_visible: false,
                    tab_layout: TabLayout::Horizontal,
                    tabs_sidebar_motion: Default::default(),
                    files_sidebar_motion: Default::default(),
                    sidebar_compact: false,
                    files_sidebar_compact: false,
                    tabs_sidebar_width: gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH,
                    files_sidebar_width: gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH,
                    badge_picker: None,
                    open_menu: None,
                    workspace_rename: None,
                    dragged_workspace: None,
                    tab_selection: None,
                    tab_search: cx.new(|cx| InputState::new(window, cx)),
                    tab_search_language: crate::shared::i18n::language(),
                    save_task: Some(Task::ready(())),
                    _title_poll: Task::ready(()),
                    _lifecycle: vec![cx.observe_window_activation(window, |_, _, cx| cx.notify())],
                    notices: cx.new(|_| Notices::default()),
                    announced_update: None,
                    startup_settled: false,
                    renaming: None,
                    surge: None,
                    surge_runs: 0,
                    pet: cx.new(crate::features::pets::PetOverlay::new),
                    _surge_end: None,
                    stages: Vec::new(),
                    next_stage: 1,
                    opened_outside: Default::default(),
                    canvas_outside: Default::default(),
                    browser_dock_drag: None,
                    resume_welcome: None,
                    drop_hint: None,
                    closed: Vec::new(),
                    music: cx.new(|cx| Music::new(window, cx)),
                    devices: cx.new(DevicePanel::new),
                    focus: cx.focus_handle(),
                });
                test(&workspace, window, cx);
            })
        })
        .unwrap();
    }

    fn canvas_opened(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let notice = CanvasNotice::Open {
            url: CANVAS.into(),
            refreshed: false,
        };
        workspace.update(cx, |w, cx| w.show_design_canvas(notice, 1, window, cx));
    }

    fn gentle_open(workspace: &Entity<Workspace>, url: &str, window: &mut Window, cx: &mut App) {
        workspace.update(cx, |w, cx| {
            w.open_agent_page(url.into(), Some(1), false, window, cx)
        });
    }

    fn browser_open(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let (reply, _answer) = std::sync::mpsc::channel();
        let op = serde_json::json!({"op": "open", "url": CANVAS, "name": "gentle-design"});
        workspace.update(cx, |w, cx| w.browser_request(op, reply, window, cx));
    }

    #[gpui::test]
    fn design_stage_pops_out_without_losing_its_address_and_docks_back(test: &mut TestAppContext) {
        use crate::features::browser::set_card_layout;
        use gentle_core::browser::CardLayout;
        use gpui_kit::{Modifiers, VisualTestContext};

        let mut setup = None;
        with_manual_workspace(test, |workspace, _, cx| {
            workspace.update_in(cx, |w, window, cx| {
                set_card_layout(
                    CardLayout {
                        docked: false,
                        ..CardLayout::default()
                    },
                    false,
                    cx,
                );
                w.show_design_canvas(
                    CanvasNotice::Open {
                        url: CANVAS.into(),
                        refreshed: false,
                    },
                    1,
                    window,
                    cx,
                );
                w.set_stage_shown(w.stages[0].id, true, window, cx);
            });
            cx.run_until_parked();
            setup = Some((
                workspace.clone(),
                cx.update(|window, _| window.window_handle()),
            ));
        });
        let (workspace, owner) = setup.unwrap();
        let mut page = VisualTestContext::from_window(owner, test);
        let at = page
            .debug_bounds("browser-page-pop-out")
            .expect("pop out design")
            .center();
        page.simulate_click(at, Modifiers::none());
        page.run_until_parked();
        assert!(page.debug_bounds("browser-page-pop-out").is_none());
        let popup = page.update(|_, cx| {
            let w = workspace.read(cx);
            assert_eq!(w.floating_stages(cx), 0);
            let (_, panel) = w.find_stage("1", cx).expect("same automation address");
            assert_eq!(panel.read(cx).url(), CANVAS);
            assert_eq!(w.browser_tabs(cx)[0]["shown"], true);
            assert_eq!(cx.windows().len(), 2);
            cx.windows()
                .into_iter()
                .find(|handle| *handle != owner)
                .unwrap()
        });
        let mut child = VisualTestContext::from_window(popup, test);
        assert!(child.debug_bounds("browser-native-page").is_some());
        let at = child
            .debug_bounds("browser-window-dock")
            .expect("dock design")
            .center();
        child.simulate_click(at, Modifiers::none());
        child.run_until_parked();
        let mut page = VisualTestContext::from_window(owner, test);
        assert!(page.debug_bounds("browser-page-pop-out").is_some());
        page.update(|_, cx| {
            assert_eq!(cx.windows(), vec![owner]);
            assert_eq!(workspace.read(cx).browser_tabs(cx)[0]["url"], CANVAS);
        });
    }

    #[gpui::test]
    fn docked_browser_is_suspended_restored_and_not_reopened_after_close(cx: &mut TestAppContext) {
        use crate::features::browser::{card_layout, set_card_layout};
        use gentle_core::browser::CardLayout;

        with_workspace(cx, |workspace, window, cx| {
            crate::features::devices::hub(cx).update(cx, |hub, cx| {
                let mut prefs = hub.prefs();
                prefs.enabled = false;
                hub.set_prefs(prefs, cx);
            });
            let saved = CardLayout {
                dock_width: 480.,
                docked: true,
                ..CardLayout::default()
            };
            set_card_layout(saved, false, cx);
            workspace.update(cx, |w, cx| {
                w.open_blank_card(window, cx);
                let card = w.stages[0].panel.clone();
                let id = w.stages[0].id;
                let narrow = w.sidebar_layout(960., 1., 0., cx);
                assert_eq!(narrow.chat_width, 500.);
                assert_eq!(narrow.browser.width, 442.);
                assert!(w.render_browser_dock(narrow, 1., cx).is_some());

                w.devices.update(cx, |panel, cx| panel.show(cx));
                let suspended = w.sidebar_layout(960., 1., 0., cx);
                let _ = w.apply_dock_placement(false, suspended, cx);
                assert_eq!(suspended.devices.width, 400.);
                assert!(w.render_browser_dock(suspended, 1., cx).is_none());
                assert_eq!(w.browser_tabs(cx)[0]["shown"], true);

                let wide = w.sidebar_layout(1600., 1., 0., cx);
                let _ = w.apply_dock_placement(false, wide, cx);
                assert_eq!(wide.browser.width, saved.dock_width);
                assert_eq!(w.stages[0].panel, card);
                assert!(w.render_browser_dock(wide, 1., cx).is_some());

                w.set_stage_shown(id, true, window, cx);
                let requested = w.sidebar_layout(960., 1., 0., cx);
                assert_eq!(requested.devices.width, 0.);
                assert_eq!(requested.browser.width, narrow.browser.width);
                w.devices.update(cx, |panel, cx| panel.show(cx));
                let suspended = w.sidebar_layout(960., 1., 0., cx);
                let _ = w.apply_dock_placement(false, suspended, cx);
                assert!(w.render_browser_dock(suspended, 1., cx).is_none());
                w.remove_stage(id, window, cx);
                let wide = w.sidebar_layout(1600., 1., 0., cx);
                assert!(w.render_browser_dock(wide, 1., cx).is_none());
                assert!(w.browser_tabs(cx).is_empty());
                assert_eq!(card_layout(cx), saved);
            });
        });
    }

    #[gpui::test]
    fn browser_tabs_reply_is_independent_of_ui_language(cx: &mut TestAppContext) {
        use crate::shared::i18n::with_test_language;
        use gentle_core::i18n::Language;
        use serde_json::json;

        with_workspace(cx, |workspace, window, cx| {
            for (url, title) in [
                (CANVAS.to_string(), "Design canvas"),
                (format!("{CANVAS}d/settings/"), "Design · settings"),
            ] {
                let notice = CanvasNotice::Open {
                    url: url.clone(),
                    refreshed: false,
                };
                workspace.update(cx, |w, cx| w.show_design_canvas(notice, 1, window, cx));
                let expected = json!({"ok": {"tabs": [{
                    "tab": "1", "url": url, "title": title, "shown": false,
                    "driven": false, "profile": "shared"
                }]}});
                for language in Language::ALL {
                    let answer = with_test_language(language, || {
                        let (reply, answer) = std::sync::mpsc::channel();
                        workspace.update(cx, |w, cx| {
                            w.browser_request(json!({"op": "tabs"}), reply, window, cx)
                        });
                        answer.try_recv().expect("tabs answers synchronously")
                    });
                    assert_eq!(answer, expected, "{language:?}");
                }
            }
        });
    }

    #[gpui::test]
    fn manual_step_cannot_record_a_card_or_an_unpaired_tab(cx: &mut TestAppContext) {
        use crate::features::workspace::NewBrowserTab;
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.on_new_browser_tab(&NewBrowserTab, window, cx);
                w.open_blank_card(window, cx);
                let tabs = w.browser_tabs(cx);
                let tab = tabs.iter()
                    .filter_map(|t| t["tab"].as_str())
                    .find(|name| name.starts_with("tab-"))
                    .unwrap();
                let panel = w.stages[0].panel.clone();
                panel.update(cx, |p, cx| p.set_name(Some(tab.into()), cx));
                for name in ["1", tab] {
                    let (reply, answer) = std::sync::mpsc::channel();
                    w.browser_request(json!({"op":"record_step", "tab":name,
                        "target":"#next", "instruction":"Open the next page."}), reply, window, cx);
                    assert_eq!(answer.try_recv().unwrap(),
                        json!({"error":{"kind":"not_paired","message":"record_step requires the live paired browser tab"}}));
                }
                assert!(matches!(w.find_stage(tab, cx), Some((super::BrowserPage::Card(_), _))));
            });
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_step_appends_only_after_a_valid_capture_of_the_live_pair(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, None);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_requires_a_live_pair_and_instruction(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("grant"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_appends_the_original_png_as_pending(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("stable"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_accepts_an_uncertain_mark(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("unmarked"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_omits_mark_fields_without_a_target(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("no-target"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_keeps_a_step_without_an_image_on_context_drift(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("drift"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_confirms_only_with_pre_dispatch_evidence(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("action"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_rejects_consumed_unknown_and_foreign_ids(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("ids"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_rejects_deleted_pending_id_without_dispatch(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("deleted"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn capture_step_does_not_append_after_a_conversation_change(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("conversation"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn annotate_step_replaces_annotations_only_on_its_paired_draft(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("annotate"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn legacy_manual_capture_rejects_multiple_processes(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("grouped"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_begin_process_is_grant_bound_create_only_and_bounded(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("begin"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_parallel_legacy_captures_share_the_default_process(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("parallel-legacy"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_capture_routes_to_explicit_processes(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("routes"));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_step_ids_do_not_alias_across_tabs(cx: &mut TestAppContext) {
        test_manual_dispatch(cx, Some("cross-tab"));
    }

    #[cfg(unix)]
    fn test_manual_dispatch(cx: &mut TestAppContext, capture_rule: Option<&str>) {
        use std::{cell::RefCell, io::Cursor, rc::Rc};

        use crate::features::{
            browser::manual::Fixture, session::TestBackend, workspace::NewBrowserTab,
        };
        use gentle_core::manual::{Mark, Pairing, Rectangle};
        use gpui_kit::VisualTestContext;
        use serde_json::json;

        let mut setup = None;
        let before =
            json!({"viewport":[200.,100.], "rect":[20.,10.,40.,20.], "view":[200.,100.,0.,80.,2.]});
        let fixture = Rc::new(RefCell::new(Fixture {
            operations: vec![],
            shot: None,
            before: before.clone(),
            after: before.clone(),
        }));
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.on_new_browser_tab(&NewBrowserTab, window, cx);
                let id = w.focused_pane().unwrap();
                let view = w.browser_view(id).unwrap();
                let session = view.update(cx, |view, cx| view.test_manual_pair(window, cx));
                let surface = view.read(cx).panel().read(cx).surface().clone();
                w.on_new_browser_tab(&NewBrowserTab, window, cx);
                let other_id = w.focused_pane().unwrap();
                assert_ne!(id, other_id);
                w.reveal_pane(id, window, cx);
                w.open_blank_card(window, cx);
                let name = crate::features::browser::BrowserView::tab_name(id);
                let other = crate::features::browser::BrowserView::tab_name(other_id);
                let card = w.stages[0].panel.clone();
                card.update(cx, |panel, cx| panel.set_name(Some(name.clone()), cx));
                w.set_stage_shown(w.stages[0].id, false, window, cx);
                assert!(matches!(
                    w.find_stage(&name, cx),
                    Some((super::BrowserPage::Card(_), _))
                ));
                if matches!(capture_rule, Some("action" | "ids" | "drift" | "deleted")) {
                    card.update(cx, |panel, cx| panel.set_name(None, cx));
                    let other_view = w.browser_view(other_id).unwrap();
                    let other_surface = other_view.read(cx).panel().read(cx).surface().clone();
                    other_surface.update(cx, |surface, _| {
                        surface.manual_fixture = Some(fixture.clone())
                    });
                }
                surface.update(cx, |surface, cx| {
                    surface.show(cx);
                    surface.manual_fixture = Some(fixture.clone());
                });
                setup = Some((
                    workspace.clone(),
                    window.window_handle(),
                    view,
                    session,
                    surface,
                    name,
                    other,
                ));
            });
        });
        let (workspace, window, view, session, surface, name, other) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        let backend = TestBackend::start(&session, &mut cx);
        let set_grant = |grant, cx: &mut VisualTestContext| {
            session.read_with(cx, |session, _| session.test_manual_grant(grant));
        };
        set_grant("old-grant", &mut cx);
        set_grant("paired-grant", &mut cx);
        let request = |tab: &str, grant: &str, cx: &mut VisualTestContext| {
            let (reply, answer) = std::sync::mpsc::channel();
            cx.update(|window, cx| {
                workspace.update(cx, |w, cx| {
                    w.browser_request_with_grant(
                        json!({"op":"record_step", "tab":tab, "target":"#next", "instruction":" Open the next page. "}),
                        Some(grant.into()), reply, window, cx);
                });
            });
            cx.run_until_parked();
            answer
        };
        let steps = |cx: &VisualTestContext| {
            view.read_with(cx, |view, _| view.manual_draft().steps().len())
        };
        let denied = json!({"error":{"kind":"not_paired","message":"record_step requires the live paired browser tab"}});
        for (tab, grant) in [
            (&*name, "old-grant"),
            (&*name, "forged-grant"),
            (&*other, "paired-grant"),
            ("1", "paired-grant"),
        ] {
            assert_eq!(request(tab, grant, &mut cx).try_recv().unwrap(), denied);
        }
        assert!(fixture.borrow().operations.is_empty());
        assert_eq!(steps(&cx), 0);

        let png = |width, height| {
            let mut bytes = Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(width, height)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let valid = png(401, 200); // Different backing scale, with one pixel of rounding.
        let finish = |bytes, cx: &mut VisualTestContext| {
            let done = fixture.borrow_mut().shot.take().unwrap();
            done(Ok(bytes));
            cx.run_until_parked();
        };
        if let Some(rule) = capture_rule {
            let dispatch = |op, grant: Option<&str>, cx: &mut VisualTestContext| {
                let (reply, answer) = std::sync::mpsc::channel();
                cx.update(|window, cx| {
                    workspace.update(cx, |w, cx| {
                        w.browser_request_with_grant(
                            op,
                            grant.map(str::to_owned),
                            reply,
                            window,
                            cx,
                        );
                    });
                });
                cx.run_until_parked();
                answer
            };
            let capture = |tab: &str| {
                json!({
                    "op":"capture_step", "tab":tab, "target":"#next", "instruction":" Open the next page. "
                })
            };
            let begin = |tab: &str| json!({"op":"begin_process","tab":tab,"title":"Setup","description":"For operators"});
            if rule == "begin" {
                let other_view =
                    workspace.read_with(&cx, |w, _| w.named_browser_view(&other).unwrap().1);
                let other_session = other_view.update_in(&mut cx, |view, window, cx| {
                    view.test_manual_pair(window, cx)
                });
                let other_backend = TestBackend::start(&other_session, &mut cx);
                other_session.read_with(&cx, |session, _| session.test_manual_grant("other-grant"));
                let denied = json!({"error":{"kind":"not_paired",
                    "message":"begin_process requires the live paired browser tab"}});
                for (tab, grant) in [
                    (&*name, None),
                    (&*name, Some("old-grant")),
                    (&*name, Some("other-grant")),
                    (&*other, Some("paired-grant")),
                    ("1", Some("paired-grant")),
                ] {
                    assert_eq!(
                        dispatch(begin(tab), grant, &mut cx).try_recv(),
                        Ok(denied.clone())
                    );
                    view.read_with(&cx, |view, _| {
                        let draft = view.manual_draft();
                        assert!(draft.processes().is_empty());
                        assert!(!draft.is_dirty());
                        assert_eq!(draft.last_step_number(), 0);
                    });
                }
                let create = |cx: &mut VisualTestContext| {
                    dispatch(begin(&name), Some("paired-grant"), cx)
                        .try_recv()
                        .unwrap()
                };
                let mut invalid = begin(&name);
                invalid["title"] = json!(" ");
                assert_eq!(
                    dispatch(invalid, Some("paired-grant"), &mut cx).try_recv(),
                    Ok(json!({"error":{"kind":"bad_op","message":"begin_process needs a title"}}))
                );
                assert_eq!(create(&mut cx), json!({"ok":{"process_id":1}}));
                let mut targeted = begin(&name);
                targeted["process_id"] = json!(1);
                targeted["title"] = json!("Do not replace");
                targeted["description"] = json!("Do not add");
                view.update(&mut cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    assert!(draft.is_dirty());
                    draft.mark_saved("fixture".into());
                });
                assert_eq!(
                    dispatch(targeted, Some("paired-grant"), &mut cx).try_recv(),
                    Ok(
                        json!({"error":{"kind":"bad_op","message":"begin_process does not accept process_id"}})
                    )
                );
                view.update(&mut cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    assert_eq!(draft.processes().len(), 1);
                    assert!(draft.steps().is_empty());
                    assert_eq!(draft.last_step_number(), 0);
                    assert!(!draft.is_dirty());
                    assert_eq!(
                        (
                            draft.process(1).unwrap().title.as_str(),
                            draft.process(1).unwrap().description.as_str()
                        ),
                        ("Setup", "For operators")
                    );
                    assert!(draft.edit_process(
                        1,
                        "Edited setup".into(),
                        "Edited description".into()
                    ));
                    for _ in 2..1024 {
                        draft.create_process("Other".into(), String::new()).unwrap();
                    }
                });
                assert_eq!(create(&mut cx), json!({"ok":{"process_id":1024}}));
                let snapshot = |cx: &VisualTestContext| {
                    view.read_with(cx, |view, _| {
                        let draft = view.manual_draft();
                        assert!(draft.steps().is_empty());
                        assert_eq!(draft.last_step_number(), 0);
                        (
                            draft
                                .processes()
                                .iter()
                                .map(|process| {
                                    (
                                        process.id,
                                        process.title.clone(),
                                        process.description.clone(),
                                    )
                                })
                                .collect::<Vec<_>>(),
                            draft.is_dirty(),
                        )
                    })
                };
                view.update(&mut cx, |view, _| {
                    view.manual_draft_mut().mark_saved("full".into())
                });
                let before = snapshot(&cx);
                assert_eq!(before.0.len(), 1024);
                assert_eq!(
                    before.0[0],
                    (1, "Edited setup".into(), "Edited description".into())
                );
                assert_eq!(
                    create(&mut cx),
                    json!({"error":{"kind":"bad_op",
                    "message":"This manual already has the maximum number of processes"}})
                );
                assert_eq!(snapshot(&cx), before);
                other_view.read_with(&cx, |view, _| {
                    assert!(view.manual_draft().processes().is_empty());
                    assert!(!view.manual_draft().is_dirty());
                    assert_eq!(view.manual_draft().last_step_number(), 0);
                });
                assert!(fixture.borrow().operations.is_empty());
                other_backend.stop(&other_session, &mut cx);
                backend.stop(&session, &mut cx);
                return;
            }
            let suggested_crop =
                json!({"x":0.020000000000000018,"y":0.020000000000000018,"w":0.36,"h":0.36});
            if rule == "parallel-legacy" {
                let prepared = json!({"context":{"document":"document-1","url":"https://example.dev/",
                    "scroll":[0.,80.],"viewport":[200.,100.,200.,100.,0.,0.,1.,2.],"revision":0},
                    "mark":before});
                fixture.borrow_mut().before = prepared.clone();
                fixture.borrow_mut().after = prepared;
                let start = |cx: &mut VisualTestContext| {
                    let answer = dispatch(capture(&name), Some("paired-grant"), cx);
                    assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
                    answer
                };
                let first = start(&mut cx);
                let first_shot = fixture.borrow_mut().shot.take().unwrap();
                let second = start(&mut cx);
                view.read_with(&cx, |view, _| {
                    assert!(view.manual_draft().processes().is_empty());
                    assert!(view.manual_draft().steps().is_empty());
                });
                assert_eq!(
                    fixture.borrow().operations,
                    [
                        "capturePrepare",
                        "screenshot",
                        "capturePrepare",
                        "screenshot"
                    ]
                );
                first_shot(Ok(valid.clone()));
                cx.run_until_parked();
                finish(valid.clone(), &mut cx);
                let ids = [first, second].map(|answer| {
                    let answer = answer.try_recv().unwrap();
                    let id = answer["ok"]
                        .as_str()
                        .unwrap_or_else(|| panic!("capture failed: {answer}"));
                    assert_eq!(
                        answer,
                        json!({"ok":id,"dimensions":[401,200],
                        "target_rect":{"x":0.1,"y":0.1,"w":0.2,"h":0.2},
                        "suggested_crop":suggested_crop})
                    );
                    id.to_owned()
                });
                assert_ne!(ids[0], ids[1]);
                view.read_with(&cx, |view, _| {
                    let draft = view.manual_draft();
                    let [process] = draft.processes() else {
                        panic!("expected one default process")
                    };
                    assert_eq!(
                        draft
                            .steps_in_process(process.id)
                            .map(|step| step.id.as_str())
                            .collect::<Vec<_>>(),
                        ids
                    );
                });
                backend.stop(&session, &mut cx);
                return;
            }
            if rule == "routes" {
                let ids = view.update(&mut cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    [
                        draft
                            .create_process("Setup".into(), "For operators".into())
                            .unwrap(),
                        draft
                            .create_process("Review".into(), "For reviewers".into())
                            .unwrap(),
                    ]
                });
                for (op, process_id, strict) in [
                    ("capture_step", ids[0], false),
                    ("record_step", ids[1], true),
                    ("capture_step", ids[0], false),
                    ("capture_step", ids[1], false),
                ] {
                    let mut request = capture(&name);
                    request["op"] = json!(op);
                    request["process_id"] = json!(process_id);
                    let measurement = if strict {
                        before.clone()
                    } else {
                        json!({"context":{"document":"document-1","url":"https://example.dev/",
                            "scroll":[0.,80.],"viewport":[200.,100.,200.,100.,0.,0.,1.,2.],"revision":0},
                            "mark":before})
                    };
                    fixture.borrow_mut().before = measurement.clone();
                    fixture.borrow_mut().after = measurement;
                    let answer = dispatch(request, Some("paired-grant"), &mut cx);
                    assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
                    view.update(&mut cx, |view, _| {
                        assert!(view.manual_draft_mut().edit_process(
                            ids[0],
                            "Edited setup".into(),
                            "Edited description".into()
                        ));
                    });
                    finish(valid.clone(), &mut cx);
                    let reply = answer.try_recv().unwrap();
                    view.read_with(&cx, |view, _| {
                        let draft = view.manual_draft();
                        let step = draft.steps().last().unwrap();
                        assert!(draft.steps_in_process(process_id).any(|routed| routed.id == step.id));
                        assert_eq!(step.pairing, if strict { Pairing::Confirmed } else { Pairing::Pending });
                        assert_eq!(step.capture.as_ref().unwrap().png, valid);
                        assert_eq!(draft.process(ids[0]).unwrap().title, "Edited setup");
                        assert_eq!(draft.process(ids[0]).unwrap().description, "Edited description");
                        let expected = if strict { json!({"ok":step.id}) } else {
                            json!({"ok":step.id,"dimensions":[401,200],"target_rect":
                                step.capture.as_ref().unwrap().marks.first().and_then(|mark| match mark {
                                    Mark::Rect(rect) => Some(rect), _ => None
                                }),"suggested_crop":suggested_crop})
                        };
                        assert_eq!(reply, expected);
                    });
                }
                view.read_with(&cx, |view, _| {
                    let draft = view.manual_draft();
                    assert_eq!(draft.processes().len(), 2);
                    assert_eq!(draft.steps_in_process(ids[0]).count(), 2);
                    assert_eq!(draft.steps_in_process(ids[1]).count(), 2);
                });
                backend.stop(&session, &mut cx);
                return;
            }
            if rule == "grouped" {
                use gentle_core::manual::Draft;

                let grouped = || {
                    let mut draft = Draft::default();
                    for title in ["First", "Second"] {
                        draft.create_process(title.into(), String::new());
                    }
                    draft.mark_saved("grouped-fixture".into());
                    draft
                };
                let unchanged = |cx: &VisualTestContext| {
                    view.read_with(cx, |view, _| {
                        let draft = view.manual_draft();
                        assert_eq!(draft.saved_id(), Some("grouped-fixture"));
                        assert!(!draft.is_dirty());
                        assert_eq!(draft.processes().len(), 2);
                        assert!(draft.steps().is_empty());
                        assert_eq!(draft.last_step_number(), 0);
                    });
                };
                for (name_of_op, prepare) in [
                    ("record_step", "manualPrepare"),
                    ("capture_step", "capturePrepare"),
                ] {
                    let mut op = capture(&name);
                    op["op"] = json!(name_of_op);
                    let denied = json!({"error":{"kind":"not_paired",
                        "message":format!("{name_of_op} requires the live paired browser tab")}});
                    let unsupported = json!({"error":{"kind":"unsupported",
                        "message":format!("{name_of_op} requires process_id when the manual has multiple processes")}});
                    view.update(&mut cx, |view, _| *view.manual_draft_mut() = grouped());
                    assert_eq!(
                        dispatch(op.clone(), Some("old-grant"), &mut cx).try_recv(),
                        Ok(denied)
                    );
                    let answer = dispatch(op.clone(), Some("paired-grant"), &mut cx).try_recv();
                    assert!(
                        fixture.borrow().operations.is_empty(),
                        "{name_of_op}: started native capture: {:?}",
                        fixture.borrow().operations
                    );
                    assert_eq!(answer, Ok(unsupported));
                    unchanged(&cx);
                    op["process_id"] = json!(99);
                    assert_eq!(
                        dispatch(op.clone(), Some("paired-grant"), &mut cx).try_recv(),
                        Ok(
                            json!({"error":{"kind":"not_found","message":"no manual process matches process_id"}})
                        )
                    );
                    assert!(fixture.borrow().operations.is_empty());
                    unchanged(&cx);

                    // The reopened draft may reuse the same process IDs.
                    op["process_id"] = json!(1);
                    let measurement = if name_of_op == "capture_step" {
                        json!({"context":{"document":"document-1","url":"https://example.dev/",
                            "scroll":[0.,80.],"viewport":[200.,100.,200.,100.,0.,0.,1.,2.],"revision":0},
                            "mark":before})
                    } else {
                        before.clone()
                    };
                    fixture.borrow_mut().before = measurement.clone();
                    fixture.borrow_mut().after = measurement;
                    let answer = dispatch(op, Some("paired-grant"), &mut cx);
                    assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
                    assert_eq!(fixture.borrow().operations, [prepare, "screenshot"]);
                    view.update(&mut cx, |view, _| view.replace_manual_draft(grouped()));
                    finish(valid.clone(), &mut cx);
                    assert_eq!(
                        answer.try_recv(),
                        Ok(json!({"error":{"kind":"changed",
                        "message":"The manual draft or destination changed during capture"}}))
                    );
                    assert_eq!(fixture.borrow().operations, [prepare, "screenshot"]);
                    unchanged(&cx);
                    fixture.borrow_mut().operations.clear();
                }
                backend.stop(&session, &mut cx);
                return;
            }
            if rule == "cross-tab" {
                let answer = request(&name, "paired-grant", &mut cx);
                finish(valid.clone(), &mut cx);
                let answer = answer.try_recv().unwrap();
                let local = answer["ok"].as_str().expect("record_step ID");
                let (marks, before) = view.update(&mut cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.mark_saved("fixture".into());
                    let capture = draft.steps()[0].capture.as_ref().unwrap();
                    (capture.marks.clone(), draft.last_step_number())
                });
                let (foreign_record, foreign_capture) = cx.update(|_, cx| {
                    workspace.update(cx, |w, cx| {
                        let (_, other) = w.named_browser_view(&other).unwrap();
                        other.update(cx, |view, _| {
                            (
                                view.append_manual_step(
                                    None,
                                    "Different step".into(),
                                    gentle_core::manual::Capture {
                                        png: valid.clone(),
                                        dimensions: [401, 200],
                                        crop: None,
                                        marks: marks.clone(),
                                    },
                                ),
                                view.append_pending_capture(
                                    None,
                                    "Pending".into(),
                                    None,
                                    "other",
                                    1,
                                ),
                            )
                        })
                    })
                });
                let answer = dispatch(
                    json!({"op":"annotate_step","tab":name,"step_id":foreign_record,
                        "crop":{"x":0.25,"y":0.25,"w":0.5,"h":0.5}, "marks":[]}),
                    Some("paired-grant"),
                    &mut cx,
                )
                .try_recv()
                .unwrap();
                backend.stop(&session, &mut cx);
                assert_eq!(
                    answer,
                    json!({"error":{"kind":"not_found","message":"no captured manual step matches step_id"}})
                );
                view.read_with(&cx, |view, _| {
                    let draft = view.manual_draft();
                    let [step] = draft.steps() else {
                        panic!("expected one step")
                    };
                    assert_eq!(step.id, local);
                    let unchanged = step.capture.as_ref().unwrap();
                    assert_eq!(unchanged.png, valid);
                    assert_eq!(unchanged.crop, None);
                    assert_eq!(unchanged.marks, marks);
                    assert!(!draft.is_dirty());
                    assert_eq!(draft.last_step_number(), before);
                });
                assert_ne!(local, foreign_record);
                assert_ne!(local, foreign_capture);
                assert_ne!(foreign_record, foreign_capture);
                return;
            }
            if rule == "grant" {
                let denied = json!({"error":{"kind":"not_paired","message":"capture_step requires the live paired browser tab"}});
                for (tab, grant) in [
                    (&*name, "old-grant"),
                    (&*name, "forged-grant"),
                    (&*other, "paired-grant"),
                    ("1", "paired-grant"),
                ] {
                    assert_eq!(
                        dispatch(capture(tab), Some(grant), &mut cx)
                            .try_recv()
                            .unwrap(),
                        denied
                    );
                }
                let mut blank = capture(&name);
                blank["instruction"] = json!(" ");
                assert_eq!(
                    dispatch(blank, Some("paired-grant"), &mut cx)
                        .try_recv()
                        .unwrap(),
                    json!({"error":{"kind":"bad_op","message":"capture_step needs an instruction"}})
                );
                assert_eq!(steps(&cx), 0);
                assert!(fixture.borrow().operations.is_empty());
            } else {
                let mark_absent = matches!(rule, "unmarked" | "no-target");
                let before = json!({
                    "context":{"document":"document-1","url":"https://example.dev/","scroll":[0.,80.],
                        "viewport":[200.,100.,200.,100.,0.,0.,1.,2.],"revision":0},
                    "mark": if mark_absent { serde_json::Value::Null } else { before },
                    "mark_skipped": if rule == "unmarked" { json!("covered") } else { json!(null) }
                });
                let mut after = before.clone();
                if rule == "drift" {
                    after["context"]["url"] = json!("https://example.dev/next");
                }
                fixture.borrow_mut().before = before;
                fixture.borrow_mut().after = after;
                let start = |grant, cx: &mut VisualTestContext| {
                    let mut request = capture(&name);
                    if rule == "no-target" {
                        request.as_object_mut().unwrap().remove("target");
                    }
                    let answer = dispatch(request, Some(grant), cx);
                    assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
                    finish(valid.clone(), cx);
                    let answer = answer.try_recv().unwrap();
                    let id = answer["ok"].as_str().expect("a step ID");
                    let dimensions = if rule == "drift" {
                        json!(null)
                    } else {
                        json!([401, 200])
                    };
                    let target = if rule == "drift" || mark_absent {
                        json!(null)
                    } else {
                        json!({"x":0.1,"y":0.1,"w":0.2,"h":0.2})
                    };
                    if rule != "annotate" {
                        let mut expected =
                            json!({"ok":id,"dimensions":dimensions,"target_rect":target});
                        match rule {
                            "unmarked" => expected["mark_skipped"] = json!("covered"),
                            "drift" => expected["mark_skipped"] = json!("changed"),
                            "no-target" => {}
                            _ => expected["suggested_crop"] = suggested_crop.clone(),
                        }
                        assert_eq!(answer, expected);
                    }
                    id.to_owned()
                };
                let foreign = if rule == "ids" {
                    set_grant("old-grant", &mut cx);
                    let id = start("old-grant", &mut cx);
                    set_grant("paired-grant", &mut cx);
                    Some(id)
                } else {
                    None
                };
                let id = start("paired-grant", &mut cx);
                assert_eq!(steps(&cx), if foreign.is_some() { 2 } else { 1 });
                assert_eq!(
                    &fixture.borrow().operations[if foreign.is_some() { 3 } else { 0 }..],
                    ["capturePrepare", "screenshot", "captureRecheck"]
                );
                let rectangle = Mark::Rect(Rectangle {
                    x: 0.1,
                    y: 0.1,
                    width: 0.2,
                    height: 0.2,
                });
                let check = |id: &str, confirmed: bool, cx: &VisualTestContext| {
                    view.read_with(cx, |view, _| {
                        let draft = view.manual_draft();
                        let [process] = draft.processes() else {
                            panic!("expected one process")
                        };
                        let step = draft
                            .steps_in_process(process.id)
                            .find(|step| step.id == id)
                            .unwrap();
                        assert_eq!(step.instruction, "Open the next page.");
                        assert_eq!(
                            step.pairing,
                            if confirmed {
                                Pairing::Confirmed
                            } else {
                                Pairing::Pending
                            }
                        );
                        if rule == "drift" {
                            assert!(step.capture.is_none());
                        } else {
                            let capture = step.capture.as_ref().unwrap();
                            assert_eq!(capture.png, valid);
                            assert_eq!(capture.dimensions, [401, 200]);
                            assert_eq!(
                                capture.marks.as_slice(),
                                if mark_absent {
                                    &[]
                                } else {
                                    std::slice::from_ref(&rectangle)
                                }
                            );
                        }
                    });
                };
                check(&id, false, &cx);
                if rule == "annotate" {
                    let (no_image, foreign) = cx.update(|_, cx| {
                        workspace.update(cx, |w, cx| {
                            let (_, other) = w.named_browser_view(&other).unwrap();
                            (
                                view.update(cx, |view, _| {
                                    let id = view.append_pending_capture(
                                        None,
                                        "No image".into(),
                                        None,
                                        "paired-grant",
                                        1,
                                    );
                                    view.manual_draft_mut().mark_saved("fixture".into());
                                    id
                                }),
                                other.update(cx, |view, _| {
                                    view.append_pending_capture(
                                        None,
                                        "Foreign".into(),
                                        None,
                                        "other",
                                        1,
                                    )
                                }),
                            )
                        })
                    });
                    let crop = json!({"x":0.125,"y":0.25,"w":0.75,"h":0.5});
                    let marks = json!([
                        {"kind":"rect","x":0.25,"y":0.25,"w":0.5,"h":0.25},
                        {"kind":"arrow","from":[0.0,0.0],"to":[1.0,1.0]}
                    ]);
                    let annotate = |tab: &str, step_id: &str| {
                        json!({"op":"annotate_step","tab":tab,
                        "step_id":step_id,"crop":crop,"marks":marks})
                    };
                    let snapshot = |cx: &VisualTestContext| {
                        view.read_with(cx, |v, _| {
                            let draft = v.manual_draft();
                            (
                                draft
                                    .encode_document(|_| format!("capture-{}.png", "0".repeat(64))),
                                draft.is_dirty(),
                                draft.last_step_number(),
                            )
                        })
                    };
                    let before = snapshot(&cx);
                    assert!(!before.1);
                    let rejected = |kind, message| json!({"error":{"kind":kind,"message":message}});
                    let denied = rejected(
                        "not_paired",
                        "annotate_step requires the live paired browser tab",
                    );
                    let missing = rejected("not_found", "no captured manual step matches step_id");
                    let mut malformed = annotate(&name, &id);
                    malformed["crop"]["w"] = json!(1);
                    let operations = fixture.borrow().operations.clone();
                    for (op, grant, expected) in [
                        (annotate(&name, &id), None, denied.clone()),
                        (annotate(&name, &id), Some("old-grant"), denied.clone()),
                        (annotate(&other, &id), Some("paired-grant"), denied),
                        (
                            annotate(&name, &foreign),
                            Some("paired-grant"),
                            missing.clone(),
                        ),
                        (
                            annotate(&name, "unknown"),
                            Some("paired-grant"),
                            missing.clone(),
                        ),
                        (annotate(&name, &no_image), Some("paired-grant"), missing),
                        (
                            malformed,
                            Some("paired-grant"),
                            rejected("bad_op", "annotate_step needs an in-bounds, non-empty crop"),
                        ),
                    ] {
                        assert_eq!(dispatch(op, grant, &mut cx).try_recv().unwrap(), expected);
                        assert_eq!(snapshot(&cx), before);
                        check(&id, false, &cx);
                    }
                    for (x, y, w, h) in [(1.0, 0.0, 1e-16, 1.0), (0.0, 1.0, 1.0, 1e-16)] {
                        let mut bad_crop = annotate(&name, &id);
                        bad_crop["crop"] = json!({"x":x,"y":y,"w":w,"h":h});
                        let mut bad_mark = annotate(&name, &id);
                        bad_mark["marks"] = json!([{"kind":"rect","x":x,"y":y,"w":w,"h":h}]);
                        for (op, message) in [
                            (bad_crop, "annotate_step needs an in-bounds, non-empty crop"),
                            (bad_mark, "annotate_step needs in-bounds, non-empty marks"),
                        ] {
                            assert_eq!(
                                dispatch(op, Some("paired-grant"), &mut cx)
                                    .try_recv()
                                    .unwrap(),
                                rejected("bad_op", message)
                            );
                            assert_eq!(snapshot(&cx), before);
                            check(&id, false, &cx);
                        }
                    }
                    assert_eq!(
                        dispatch(annotate(&name, &id), Some("paired-grant"), &mut cx)
                            .try_recv()
                            .unwrap(),
                        json!({"ok":id})
                    );
                    let (document, dirty, count) = snapshot(&cx);
                    assert!(dirty);
                    assert_eq!(count, before.2);
                    let mut expected: serde_json::Value =
                        serde_json::from_slice(&before.0.unwrap()).unwrap();
                    expected["steps"][0]["capture"]["crop"] = crop;
                    expected["steps"][0]["capture"]["marks"] = marks;
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&document.unwrap()).unwrap(),
                        expected
                    );
                    view.read_with(&cx, |v, _| {
                        assert_eq!(
                            v.manual_draft().steps()[0].capture.as_ref().unwrap().png,
                            valid
                        );
                    });
                    assert_eq!(fixture.borrow().operations, operations);
                }
                if rule == "conversation" {
                    let answer = dispatch(capture(&name), Some("paired-grant"), &mut cx);
                    assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
                    let conversation = session.read_with(&cx, |session, _| session.conversation());
                    session.update_in(&mut cx, |session, window, cx| {
                        session.new_session(window, cx)
                    });
                    assert_ne!(
                        session.read_with(&cx, |session, _| session.conversation()),
                        conversation
                    );
                    finish(valid.clone(), &mut cx);
                    assert_eq!(
                        answer.try_recv().unwrap(),
                        json!({"error":{"kind":"not_paired","message":"capture_step requires the live paired browser tab"}})
                    );
                    assert_eq!(steps(&cx), 1);
                    check(&id, false, &cx);
                }
                if rule == "deleted" {
                    view.update(&mut cx, |view, cx| {
                        assert!(view.manual_draft_mut().delete_step(&id));
                        cx.notify();
                    });
                    let snapshot = |cx: &VisualTestContext| {
                        view.read_with(cx, |view, _| {
                            let draft = view.manual_draft();
                            (
                                draft.encode_document(|_| unreachable!()).unwrap(),
                                draft.is_dirty(),
                                draft.last_step_number(),
                            )
                        })
                    };
                    let before = snapshot(&cx);
                    let operations = fixture.borrow().operations.clone();
                    let action = |step_id| json!({"op":"act", "tab":name, "action":"click", "target":"#next", "step_id":step_id});
                    let unknown = dispatch(action("unknown"), Some("paired-grant"), &mut cx)
                        .try_recv()
                        .unwrap();
                    let deleted = dispatch(action(&id), Some("paired-grant"), &mut cx)
                        .try_recv()
                        .unwrap();
                    assert_eq!(
                        unknown,
                        json!({"error":{"kind":"not_found","message":"no pending manual step matches step_id"}})
                    );
                    assert_eq!(snapshot(&cx), before);
                    assert_eq!(
                        (deleted, &fixture.borrow().operations),
                        (unknown, &operations)
                    );

                    let in_flight = start("paired-grant", &mut cx);
                    fixture.borrow_mut().after["action_matches"] = json!(true);
                    let operations = fixture.borrow().operations.len();
                    let (reply, answer) = std::sync::mpsc::channel();
                    cx.update(|window, cx| {
                        workspace.update(cx, |w, cx| {
                            w.browser_request_with_grant(
                                action(&in_flight),
                                Some("paired-grant".into()),
                                reply,
                                window,
                                cx,
                            );
                        });
                        view.update(cx, |view, cx| {
                            assert!(view.manual_draft_mut().delete_step(&in_flight));
                            cx.notify();
                        });
                    });
                    let after_deletion = snapshot(&cx);
                    cx.run_until_parked();
                    assert_eq!(
                        answer.try_recv().unwrap(),
                        json!({"ok":{
                            "done":true,"url":"https://example.dev/","title":"Test",
                            "step":{"id":in_flight,"paired":false}
                        }})
                    );
                    assert_eq!(&fixture.borrow().operations[operations..], ["act:pair"]);
                    assert_eq!(snapshot(&cx), after_deletion);
                }
                if matches!(rule, "action" | "ids" | "drift") {
                    let act = |id: Option<&str>, matches, cx: &mut VisualTestContext| {
                        let mut op =
                            json!({"op":"act", "tab":name, "action":"click", "target":"#next"});
                        if let Some(id) = id {
                            op["step_id"] = json!(id);
                        }
                        fixture.borrow_mut().after["action_matches"] = json!(matches);
                        dispatch(op, Some("paired-grant"), cx).try_recv().unwrap()
                    };
                    let plain =
                        json!({"ok":{"done":true,"url":"https://example.dev/","title":"Test"}});
                    let with_step = |id: &str, paired: bool| {
                        let mut answer = plain.clone();
                        answer["ok"]["step"] = json!({"id": id, "paired": paired});
                        answer
                    };
                    let operations = || fixture.borrow().operations.clone();
                    let before = operations().len();
                    assert_eq!(act(None, true, &mut cx), plain);
                    assert_eq!(&operations()[before..], ["act"]);
                    check(&id, false, &cx);
                    if rule == "drift" {
                        let before = operations().len();
                        assert_eq!(act(Some(&id), true, &mut cx), with_step(&id, false));
                        assert_eq!(&operations()[before..], ["act"]);
                        check(&id, false, &cx);
                        assert_eq!(steps(&cx), 1);
                    } else if rule == "action" {
                        let before = operations().len();
                        assert_eq!(act(Some(&id), true, &mut cx), with_step(&id, true));
                        assert_eq!(&operations()[before..], ["act:pair"]);
                        check(&id, true, &cx);
                        let second = start("paired-grant", &mut cx);
                        let before = operations().len();
                        assert_eq!(
                            act(Some(&second), false, &mut cx),
                            with_step(&second, false)
                        );
                        assert_eq!(&operations()[before..], ["act:pair"]);
                        check(&second, false, &cx);
                        assert_eq!(steps(&cx), 2);
                    } else {
                        let not_found = json!({"error":{"kind":"not_found","message":"no pending manual step matches step_id"}});
                        let foreign = foreign.unwrap();
                        let before = operations();
                        let unknown = act(Some("unknown"), true, &mut cx);
                        let foreign_answer = act(Some(&foreign), true, &mut cx);
                        let no_dispatch = operations() == before;
                        check(&foreign, false, &cx);
                        check(&id, false, &cx);
                        assert_eq!(steps(&cx), 2);

                        let answer = act(Some(&id), true, &mut cx);
                        let before = operations();
                        let consumed = act(Some(&id), true, &mut cx);
                        let no_redispatch = operations() == before;
                        check(&id, true, &cx);
                        assert_eq!(steps(&cx), 2);
                        assert_eq!(
                            (
                                unknown,
                                foreign_answer,
                                consumed,
                                no_dispatch,
                                no_redispatch
                            ),
                            (not_found.clone(), not_found.clone(), not_found, true, true)
                        );
                        assert_eq!(answer, with_step(&id, true));
                    }
                }
            }
            backend.stop(&session, &mut cx);
            return;
        }

        let answer = request(&name, "paired-grant", &mut cx);
        assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        assert_eq!(steps(&cx), 0);
        assert_eq!(fixture.borrow().operations, ["manualPrepare", "screenshot"]);
        finish(valid.clone(), &mut cx);
        let answer = answer.try_recv().unwrap();
        let id = answer["ok"].as_str().expect("record_step ID");
        let number = |id: &str| id.strip_prefix("step-g").unwrap().parse::<u64>().unwrap();
        let first_number = number(id);
        assert_eq!(answer, json!({"ok":id}));
        assert_eq!(
            fixture.borrow().operations,
            ["manualPrepare", "screenshot", "manualRecheck"]
        );
        view.read_with(&cx, |view, _| {
            let [step] = view.manual_draft().steps() else {
                panic!("expected one complete step")
            };
            assert_eq!(step.id, id);
            assert_eq!(step.instruction, "Open the next page.");
            assert_eq!(step.pairing, Pairing::Confirmed);
            let capture = step.capture.as_ref().unwrap();
            assert_eq!(capture.png, valid);
            assert_eq!(capture.dimensions, [401, 200]);
            assert_eq!(
                capture.marks,
                [Mark::Rect(Rectangle {
                    x: 0.1,
                    y: 0.1,
                    width: 0.2,
                    height: 0.2,
                })]
            );
        });

        for bytes in [b"not a PNG".to_vec(), png(400, 400)] {
            let answer = request(&name, "paired-grant", &mut cx);
            finish(bytes, &mut cx);
            assert_eq!(
                answer.try_recv().unwrap(),
                json!({"error":{"kind":"unsupported","message":"The manual screenshot is not a matching viewport PNG"}})
            );
            assert_eq!(steps(&cx), 1);
        }

        fixture.borrow_mut().before["rect"][0] = json!(-1.);
        fixture.borrow_mut().operations.clear();
        let answer = request(&name, "paired-grant", &mut cx);
        assert_eq!(
            answer.try_recv().unwrap(),
            json!({"error":{"kind":"unsupported","message":"record_step requires an unobstructed browser viewport"}})
        );
        assert_eq!(fixture.borrow().operations, ["manualPrepare"]);
        assert_eq!(steps(&cx), 1);
        fixture.borrow_mut().before = before.clone();

        let answer = request(&name, "paired-grant", &mut cx);
        fixture.borrow_mut().after["view"][3] = json!(81.);
        finish(valid.clone(), &mut cx);
        let changed = json!({"error":{"kind":"changed","message":"The page or browser viewport changed during manual capture"}});
        assert_eq!(answer.try_recv().unwrap(), changed);
        assert_eq!(steps(&cx), 1);
        fixture.borrow_mut().after = before;

        let answer = request(&name, "paired-grant", &mut cx);
        surface.update(&mut cx, |surface, cx| {
            surface.set_covered(true, cx);
            surface.set_covered(false, cx);
        });
        finish(valid.clone(), &mut cx);
        assert_eq!(answer.try_recv().unwrap(), changed);
        assert_eq!(steps(&cx), 1);

        let answer = request(&name, "paired-grant", &mut cx);
        set_grant("next-grant", &mut cx);
        finish(valid.clone(), &mut cx);
        assert_eq!(answer.try_recv().unwrap(), denied);
        assert_eq!(steps(&cx), 1);

        let answer = request(&name, "next-grant", &mut cx);
        assert_eq!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        let conversation = session.read_with(&cx, |session, _| session.conversation());
        session.update_in(&mut cx, |session, window, cx| {
            session.new_session(window, cx)
        });
        assert_ne!(
            session.read_with(&cx, |session, _| session.conversation()),
            conversation
        );
        finish(valid.clone(), &mut cx);
        let stale_conversation = answer.try_recv().unwrap();
        let steps_after_switch = steps(&cx);

        let answer = request(&name, "next-grant", &mut cx);
        finish(valid, &mut cx);
        let current_conversation = answer.try_recv().unwrap();
        backend.stop(&session, &mut cx);
        assert_eq!(stale_conversation, denied);
        assert_eq!(steps_after_switch, 1);
        let id = current_conversation["ok"].as_str().expect("record_step ID");
        assert_eq!(current_conversation, json!({"ok":id}));
        assert!(number(id) > first_number);
        assert_eq!(steps(&cx), 2);
        view.read_with(&cx, |view, _| {
            let draft = view.manual_draft();
            let [process] = draft.processes() else {
                panic!("expected one process")
            };
            assert_eq!(draft.steps_in_process(process.id).count(), 2);
        });
        assert_eq!(
            request(&name, "next-grant", &mut cx).try_recv().unwrap(),
            denied
        );
        assert_eq!(steps(&cx), 2);
    }

    #[gpui::test]
    fn browser_tab_opens_blank(cx: &mut TestAppContext) {
        use crate::features::workspace::NewBrowserTab;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| w.on_new_browser_tab(&NewBrowserTab, window, cx));
            let snapshot = workspace.read(cx).snapshot(cx);
            let tab = &snapshot.workspaces[0].tabs[0];
            let panes = tab.layout.leaves();
            assert_eq!(panes.len(), 1);
            let saved = serde_json::to_value(&panes[0]).unwrap();
            assert_eq!(saved["kind"], "browser");
            assert_eq!(
                saved["browser"],
                serde_json::json!({"url": "about:blank", "profile": "shared"})
            );
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn manual_editor_tracks_only_its_tab_and_restores_browser_focus(cx: &mut TestAppContext) {
        use std::{cell::RefCell, rc::Rc};

        use gentle_core::manual::Capture;
        use gpui_kit::{Focusable as _, KeyBinding, Modifiers, VisualTestContext};
        use serde_json::json;

        use crate::features::{browser::manual::Fixture, workspace::CloseOverlay};
        use crate::shared::i18n::t;

        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::browser::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            crate::app::integration::register(cx);
            cx.bind_keys([KeyBinding::new(
                "escape",
                CloseOverlay,
                Some("GentleWorkspace"),
            )]);
            window.replace_root(cx, |window, cx| {
                gpui_kit::base::Root::new(workspace.clone(), window, cx)
            });
            workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let other = w.browser_view(w.focused_pane().unwrap()).unwrap();
                other.update(cx, |browser, _| {
                    browser.append_pending_capture(None, "Different tab".into(), None, "grant", 1);
                });
                w.open_browser_tab(window, cx);
                let browser = w.browser_view(w.focused_pane().unwrap()).unwrap();
                let surface = browser.read(cx).panel().read(cx).surface().clone();
                surface.update(cx, |surface, _| {
                    surface.manual_fixture = Some(Rc::new(RefCell::new(Fixture {
                        operations: vec![],
                        shot: None,
                        before: serde_json::Value::Null,
                        after: serde_json::Value::Null,
                    })));
                });
                setup = Some((workspace.clone(), window.window_handle(), browser, surface));
            });
        });
        let (workspace, window, browser, surface) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        let click = |cx: &mut VisualTestContext, selector| {
            let at = cx.debug_bounds(selector).expect(selector).center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        };
        let drawn = |cx: &mut VisualTestContext, label| cx.debug_bounds(label).is_some();
        const EDIT: &str = "browser-tab-edit-manual";
        const CLOSE: &str = "manual-editor-close";
        const STEP: &str = "Open the next page.";
        let blank = t("No recorded steps yet.");
        let pending = t("Pending verification");
        let confirmed = t("Verified automatically");

        cx.run_until_parked();
        let browser_focus = browser.read_with(&cx, |browser, cx| browser.focus_handle(cx));
        cx.update(|window, cx| assert!(surface.read(cx).manual_placement(window).is_some()));
        let generate = cx
            .debug_bounds("browser-tab-manual")
            .expect("Generate manual");
        assert!(cx.debug_bounds(EDIT).expect("Edit manual").left() >= generate.right());
        first_manual_press(&mut cx, EDIT, |cx| assert!(!drawn(cx, CLOSE)));
        assert!(drawn(&mut cx, CLOSE));
        assert!(drawn(&mut cx, blank));
        assert!(!drawn(&mut cx, "Different tab"));
        assert!(drawn(&mut cx, "manual-editor-save"));
        click(&mut cx, "manual-editor-title");
        cx.simulate_input("Account setup");
        cx.run_until_parked();
        assert!(!drawn(&mut cx, "manual-editor-intro"));
        browser.read_with(&cx, |view, _| {
            let draft = view.manual_draft();
            assert_eq!(draft.title(), "Account setup");
            assert!(draft.processes().is_empty());
            assert!(draft.is_dirty());
        });
        assert!(workspace.read_with(&cx, |w, _| w.overlay.is_some()));
        cx.update(|window, cx| {
            assert!(!browser_focus.is_focused(window));
            assert!(surface.read(cx).manual_placement(window).is_none());
        });

        // The real capture command requires an uncovered surface. Deliver a
        // synthetic draft change through the same BrowserView update boundary.
        let evidence = (
            Capture {
                png: vec![], // This test only exercises the step text and pairing.
                dimensions: [400, 200],
                crop: None,
                marks: vec![],
            },
            serde_json::from_value(json!({
                "document": "fixture", "url": "https://example.dev/", "scroll": [0., 0.],
                "viewport": [400., 200., 400., 200., 0., 0., 1., 1.], "revision": 0
            }))
            .unwrap(),
        );
        let id = browser.update(&mut cx, |browser, cx| {
            let id = browser.append_pending_capture(None, STEP.into(), Some(evidence), "grant", 1);
            cx.notify();
            id
        });
        cx.run_until_parked();
        assert!(drawn(&mut cx, STEP));
        assert!(!drawn(&mut cx, pending));
        assert!(!drawn(&mut cx, blank));
        assert!(!drawn(&mut cx, confirmed));
        browser.read_with(&cx, |view, _| {
            assert_eq!(
                view.manual_draft().steps()[0].pairing,
                gentle_core::manual::Pairing::Pending
            );
        });
        browser.update(&mut cx, |browser, cx| {
            assert!(matches!(
                browser.take_pending_capture(&id, "grant", 1),
                Some(Some(_))
            ));
            assert!(browser.finish_manual_step(&id, browser.manual_generation(), true));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(drawn(&mut cx, STEP));
        assert!(!drawn(&mut cx, confirmed));
        assert!(!drawn(&mut cx, pending));
        click(&mut cx, "manual-process-description-1");
        cx.simulate_input("Start on the welcome page.");
        cx.run_until_parked();
        click(
            &mut cx,
            Box::leak(format!("manual-image-edit-{id}").into_boxed_str()),
        );
        let notes = Box::leak(format!("manual-editor-notes-{id}").into_boxed_str());
        click(&mut cx, notes);
        cx.simulate_input("Review this before publishing.");
        cx.run_until_parked();
        click(&mut cx, STEP);
        cx.simulate_input("Please ");
        cx.run_until_parked();
        browser.read_with(&cx, |view, _| {
            let draft = view.manual_draft();
            let [step] = draft.steps() else {
                panic!("expected one step")
            };
            assert_eq!(
                draft.processes()[0].description,
                "Start on the welcome page."
            );
            assert!(step.instruction.contains("Please "));
            assert_eq!(step.notes, "Review this before publishing.");
            assert!(draft.is_dirty());
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(drawn(&mut cx, CLOSE));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!drawn(&mut cx, CLOSE));
        cx.update(|window, cx| {
            assert!(workspace.read(cx).overlay.is_none());
            assert!(browser_focus.is_focused(window));
            assert!(surface.read(cx).manual_placement(window).is_some());
        });

        click(&mut cx, EDIT);
        assert!(
            browser.read_with(&cx, |view, _| view.manual_draft().steps()[0].pairing
                == gentle_core::manual::Pairing::Confirmed)
        );
        assert!(!drawn(&mut cx, confirmed));
        click(&mut cx, CLOSE);
        assert!(!drawn(&mut cx, CLOSE));
        cx.update(|window, cx| {
            assert!(workspace.read(cx).overlay.is_none());
            assert!(browser_focus.is_focused(window));
        });
    }

    fn with_manual_workspace(
        cx: &mut TestAppContext,
        test: impl FnOnce(&Entity<Workspace>, &std::path::Path, &mut gpui_kit::VisualTestContext),
    ) {
        use crate::features::browser::manual_editor::TestDraftData;

        let data = TestDraftData::new();
        let path = data.0.clone();
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::browser::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            crate::app::integration::register(cx);
            cx.set_global(data);
            window.replace_root(cx, |window, cx| {
                gpui_kit::base::Root::new(workspace.clone(), window, cx)
            });
            setup = Some((workspace.clone(), window.window_handle()));
        });
        let (workspace, window) = setup.unwrap();
        let mut cx = gpui_kit::VisualTestContext::from_window(window, cx);
        test(&workspace, &path, &mut cx);
    }

    fn pet_agent(
        workspace: &Entity<Workspace>,
        cx: &mut gpui_kit::VisualTestContext,
    ) -> Entity<crate::features::session::SessionView> {
        workspace.update_in(cx, |ws, window, cx| {
            let pane = ws.new_agent_pane(ws.space().root.clone(), None, None, false, window, cx);
            let session = ws.panes[&pane].session.as_ref().unwrap().clone();
            session.update(cx, |session, _| session.suppress_backend_start());
            ws.push_pane_tab(pane, window, cx);
            session
        })
    }

    fn pet_event(
        session: &Entity<crate::features::session::SessionView>,
        event: serde_json::Value,
        cx: &mut gpui_kit::VisualTestContext,
    ) {
        session.update_in(cx, |session, window, cx| {
            session.receive_for_test(vec![pi_rpc::Incoming::Event(event)], window, cx);
        });
        cx.run_until_parked();
    }

    fn pet_ask_question(
        session: &Entity<crate::features::session::SessionView>,
        cx: &mut gpui_kit::VisualTestContext,
    ) {
        use pi_rpc::{Incoming, UiMethod, UiRequest};
        session.update_in(cx, |session, window, cx| {
            session.receive_for_test(
                vec![Incoming::Ui(UiRequest {
                    id: "hidden-probe".into(),
                    timeout: None,
                    method: UiMethod::Confirm {
                        title: "Hidden question".into(),
                        message: String::new(),
                    },
                })],
                window,
                cx,
            );
        });
        cx.run_until_parked();
    }

    fn pet_set_message_level(cx: &mut gpui_kit::VisualTestContext, level: &str) {
        use crate::features::pets;
        cx.update(|_, cx| {
            let mut json = pets::settings(cx).to_json();
            json["messages"] = serde_json::json!(level);
            pets::set(gentle_core::pets::Settings::from_json(&json), cx);
        });
        cx.run_until_parked();
    }

    fn pet_named_hidden_bubble(path: &std::path::Path) -> &'static str {
        let folder = path.file_name().unwrap().to_string_lossy();
        match crate::shared::i18n::language() {
            gentle_core::i18n::Language::Spanish => format!("pet-bubble:Te esperan en {folder}"),
            gentle_core::i18n::Language::English => {
                format!("pet-bubble:Waiting for you in {folder}")
            }
        }
        .leak()
    }

    #[gpui::test]
    fn pets_hidden_question_beats_visible_work_bubble(cx: &mut TestAppContext) {
        use gentle_core::pets::PetState;
        use serde_json::json;
        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                crate::features::pets::install_test_pet(path.join("settings.json"), cx)
            });
            pet_set_message_level(cx, "all");
            let hidden = pet_agent(workspace, cx);
            let visible = pet_agent(workspace, cx);
            pet_event(&visible, json!({"type":"agent_start"}), cx);
            pet_event(
                &visible,
                json!({"type":"tool_execution_start", "toolCallId":"t", "toolName":"edit", "args":{"path":"src/active.rs"}}),
                cx,
            );
            assert!(cx.debug_bounds("pet-bubble").is_some());
            pet_ask_question(&hidden, cx);
            let folder = workspace.read_with(cx, |ws, _| ws.space().root.clone());
            let state = workspace.read_with(cx, |ws, cx| ws.pet.read(cx).state_for_test());
            let named = cx.debug_bounds(pet_named_hidden_bubble(&folder)).is_some();
            assert_eq!((state, named), (PetState::Waiting, true));
        });
    }

    #[gpui::test]
    fn pets_hidden_question_bubble_survives_tab_and_level_changes(cx: &mut TestAppContext) {
        use gentle_core::pets::PetState;
        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                crate::features::pets::install_test_pet(path.join("settings.json"), cx)
            });
            pet_set_message_level(cx, "all");
            let hidden = pet_agent(workspace, cx);
            let _idle = pet_agent(workspace, cx);
            let _other_idle = pet_agent(workspace, cx);
            pet_ask_question(&hidden, cx);
            let folder = workspace.read_with(cx, |ws, _| ws.space().root.clone());
            let named = pet_named_hidden_bubble(&folder);
            let before = cx.debug_bounds(named).is_some();
            workspace.update_in(cx, |ws, window, cx| {
                let other = ws.space().tabs.len() - 2;
                ws.activate(other, window, cx);
            });
            cx.run_until_parked();
            let state = workspace.read_with(cx, |ws, cx| ws.pet.read(cx).state_for_test());
            let after = cx.debug_bounds(named).is_some();
            pet_set_message_level(cx, "states");
            let generic_id = match crate::shared::i18n::language() {
                gentle_core::i18n::Language::Spanish => "pet-bubble:Un agente te espera",
                gentle_core::i18n::Language::English => "pet-bubble:An agent is waiting for you",
            };
            let generic = cx.debug_bounds(generic_id).is_some();
            let leaked = cx.debug_bounds(named).is_some();
            pet_set_message_level(cx, "none");
            let none = cx.debug_bounds("pet-bubble").is_none();
            pet_set_message_level(cx, "all");
            let restored = cx.debug_bounds(named).is_some();
            assert_eq!(
                (state, before, after, generic, leaked, none, restored),
                (PetState::Waiting, true, true, true, false, true, true)
            );
        });
    }

    #[gpui::test]
    fn pets_selecting_idle_tab_does_not_replay_failed_tool(cx: &mut TestAppContext) {
        use gentle_core::pets::PetState;
        use serde_json::json;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                crate::features::pets::install_test_pet(path.join("settings.json"), cx);
            });
            pet_set_message_level(cx, "all");
            let hidden = pet_agent(workspace, cx);
            let visible = pet_agent(workspace, cx);
            pet_event(&hidden, json!({"type": "agent_start"}), cx);
            pet_event(
                &hidden,
                json!({"type": "tool_execution_start", "toolCallId": "t",
                       "toolName": "edit", "args": {"path": "src/old.rs"}}),
                cx,
            );
            pet_event(
                &hidden,
                json!({"type": "tool_execution_end", "toolCallId": "t",
                       "toolName": "edit", "isError": true,
                       "result": {"content": [{"type": "text", "text": "Old error"}]}}),
                cx,
            );
            pet_event(&hidden, json!({"type": "agent_settled"}), cx);
            assert!(cx.debug_bounds("pet-bubble").is_none());

            workspace.update_in(cx, |ws, window, cx| {
                ws.activate(ws.space().tabs.len() - 2, window, cx);
            });
            cx.run_until_parked();
            assert_eq!(
                workspace.read_with(cx, |ws, cx| ws.pet.read(cx).state_for_test()),
                PetState::Idle
            );
            assert!(cx.debug_bounds("pet-bubble").is_none());

            // Another agent's activity or a settings change doesn't replay it either.
            pet_event(&visible, json!({"type": "agent_start"}), cx);
            pet_set_message_level(cx, "states");
            pet_set_message_level(cx, "all");
            assert!(cx.debug_bounds("pet-bubble").is_none());
        });
    }

    #[gpui::test]
    fn pets_failure_age_is_global_across_windows(cx: &mut TestAppContext) {
        use gentle_core::pets::{FAILED_HOLD_MS, PetState};
        use serde_json::json;
        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                crate::features::pets::install_test_pet(path.join("settings.json"), cx)
            });
            let failing = pet_agent(workspace, cx);
            let _idle = pet_agent(workspace, cx);
            let (_, second) = cx.update(|_, cx| {
                gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                    cx.new(crate::features::pets::PetOverlay::new)
                })
                .unwrap()
            });
            let states = |cx: &mut gpui_kit::VisualTestContext| {
                cx.update(|_, cx| {
                    let first = workspace.read(cx).pet.read(cx).state_for_test();
                    let second = second.read(cx).state_for_test();
                    (first, second)
                })
            };
            pet_event(&failing, json!({"type":"agent_start"}), cx);
            let during = states(cx);
            pet_event(
                &failing,
                json!({"type":"tool_execution_start", "toolCallId":"review", "toolName":"gentle_review", "args":{}}),
                cx,
            );
            let review = states(cx);
            pet_event(
                &failing,
                json!({"type":"message_start", "message":{"role":"assistant", "content":[]}}),
                cx,
            );
            pet_event(
                &failing,
                json!({"type":"message_end", "message":{"role":"assistant", "stopReason":"error", "errorMessage":"Provider failed", "content":[]}}),
                cx,
            );
            pet_event(&failing, json!({"type":"agent_settled"}), cx);
            let recent = states(cx);
            std::thread::sleep(std::time::Duration::from_millis(FAILED_HOLD_MS + 10));
            workspace.update_in(cx, |ws, window, cx| {
                ws.pet.update(cx, |_, cx| cx.notify());
                second.update(cx, |_, cx| cx.notify());
                let old = ws.space().tabs.len() - 2;
                ws.activate(old, window, cx);
            });
            cx.run_until_parked();
            let old = states(cx);
            assert_eq!(
                (during, review, recent, old),
                (
                    (PetState::Running, PetState::Running),
                    (PetState::Review, PetState::Review),
                    (PetState::Failed, PetState::Failed),
                    (PetState::Idle, PetState::Idle)
                )
            );
        });
    }

    #[gpui::test]
    fn pets_bubbles_follow_events_and_clear_on_tab_change(cx: &mut TestAppContext) {
        use crate::features::pets;
        use serde_json::json;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| pets::install_test_pet(path.join("settings.json"), cx));
            let session = pet_agent(workspace, cx);
            let set_level = |level: &str, cx: &mut gpui_kit::VisualTestContext| {
                cx.update(|_, cx| {
                    let mut json = pets::settings(cx).to_json();
                    json["messages"] = json!(level);
                    pets::set(gentle_core::pets::Settings::from_json(&json), cx);
                });
                cx.run_until_parked();
            };
            let edit = |id| {
                json!({
                    "type": "tool_execution_start", "toolCallId": id,
                    "toolName": "edit", "args": {"path": "src/overlay.rs"}
                })
            };
            let detail = match crate::shared::i18n::language() {
                gentle_core::i18n::Language::Spanish => "pet-bubble:Editando overlay.rs",
                gentle_core::i18n::Language::English => "pet-bubble:Editing overlay.rs",
            };
            set_level("all", cx);
            pet_event(&session, json!({"type": "agent_start"}), cx);
            pet_event(&session, edit("first"), cx);
            let bubble = cx.debug_bounds(detail).expect("running edit bubble");
            let pet = cx.debug_bounds("pet-overlay").expect("pet");
            assert!(bubble.origin.y + bubble.size.height <= pet.origin.y);

            set_level("states", cx);
            pet_event(&session, edit("states"), cx);
            assert!(cx.debug_bounds(detail).is_none());

            set_level("none", cx);
            pet_event(&session, edit("none"), cx);
            assert!(cx.debug_bounds("pet-bubble").is_none());

            set_level("all", cx);
            pet_event(&session, edit("again"), cx);
            assert!(cx.debug_bounds(detail).is_some());
            pet_agent(workspace, cx);
            cx.run_until_parked();
            assert!(cx.debug_bounds("pet-bubble").is_none());
            pet_event(&session, edit("hidden"), cx);
            assert!(cx.debug_bounds("pet-bubble").is_none());
        });
    }

    #[gpui::test]
    fn pets_animate_from_hidden_agents_and_keep_their_details_private(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::PetState;
        use serde_json::json;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                let mut json = pets::settings(cx).to_json();
                json["messages"] = json!("all");
                pets::set(gentle_core::pets::Settings::from_json(&json), cx);
            });
            let hidden = pet_agent(workspace, cx);
            let visible = pet_agent(workspace, cx);
            let state = |cx: &mut gpui_kit::VisualTestContext| {
                workspace.read_with(cx, |ws, cx| ws.pet.read(cx).agent_state(cx))
            };
            assert_eq!(state(cx), PetState::Idle);

            // A turn in a tab nobody is looking at moves the Pal, but its
            // tools never reach the bubble.
            pet_event(&hidden, json!({"type": "agent_start"}), cx);
            pet_event(
                &hidden,
                json!({
                    "type": "tool_execution_start", "toolCallId": "t1",
                    "toolName": "edit", "args": {"path": "src/overlay.rs"}
                }),
                cx,
            );
            assert_eq!(state(cx), PetState::Running);
            assert!(cx.debug_bounds("pet-bubble").is_none());
            pet_event(&hidden, json!({"type": "agent_settled"}), cx);
            assert_eq!(state(cx), PetState::Idle);

            // A question there makes the Pal wait and say where.
            hidden.update_in(cx, |session, window, cx| {
                let request = pi_rpc::UiRequest {
                    id: "q1".into(),
                    timeout: None,
                    method: pi_rpc::UiMethod::Confirm {
                        title: "Deploy?".into(),
                        message: String::new(),
                    },
                };
                session.receive_for_test(vec![pi_rpc::Incoming::Ui(request)], window, cx);
            });
            cx.run_until_parked();
            assert_eq!(state(cx), PetState::Waiting);
            let folder = workspace.read_with(cx, |ws, _| {
                ws.space()
                    .root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            });
            let bubble = match crate::shared::i18n::language() {
                gentle_core::i18n::Language::Spanish => {
                    format!("pet-bubble:Te esperan en {folder}")
                }
                gentle_core::i18n::Language::English => {
                    format!("pet-bubble:Waiting for you in {folder}")
                }
            };
            assert!(cx.debug_bounds(bubble.leak()).is_some());
            assert!(cx.debug_bounds("pet-bubble:Deploy?").is_none());

            // Closing that tab releases its agent, and the Pal rests again.
            let released = hidden.downgrade();
            drop(hidden);
            workspace.update_in(cx, |ws, window, cx| {
                let index = ws.space().tabs.len() - 2;
                ws.close_tab_now(index, window, cx);
            });
            cx.run_until_parked();
            assert!(released.upgrade().is_none());
            assert_eq!(state(cx), PetState::Idle);
            pet_event(&visible, json!({"type": "agent_start"}), cx);
            assert_eq!(state(cx), PetState::Running);
        });
    }

    #[gpui::test]
    fn pets_sound_requires_opt_in_and_an_unattended_visible_agent(cx: &mut TestAppContext) {
        pet_sound_follows_main_window(cx, gentle_core::pets::Place::Window);
    }

    #[cfg(any(target_os = "macos", windows))]
    #[gpui::test]
    fn pets_desktop_sound_uses_main_window_attention_not_popup_attention(cx: &mut TestAppContext) {
        pet_sound_follows_main_window(cx, gentle_core::pets::Place::Desktop);
    }

    fn pet_sound_follows_main_window(cx: &mut TestAppContext, place: gentle_core::pets::Place) {
        use crate::features::{alerts::TestPetTones, pets};
        use serde_json::json;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                #[cfg(any(target_os = "macos", windows))]
                pets::desktop::init(cx);
                pets::install_test_pet(path.join("settings.json"), cx);
                cx.set_global(TestPetTones::default());
                let mut settings = pets::settings(cx).clone();
                settings.place = place;
                pets::set(settings, cx);
            });
            let session = pet_agent(workspace, cx);
            let finish = |cx: &mut gpui_kit::VisualTestContext| {
                pet_event(&session, json!({"type": "agent_start"}), cx);
                pet_event(&session, json!({"type": "agent_settled"}), cx);
            };
            cx.deactivate_window();
            cx.run_until_parked();
            finish(cx);
            cx.update(|_, cx| {
                assert!(cx.global::<TestPetTones>().0.is_empty());
                let mut json = pets::settings(cx).to_json();
                json["sound"] = json!({"enabled": true});
                pets::set(gentle_core::pets::Settings::from_json(&json), cx);
            });

            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
            finish(cx);
            cx.update(|_, cx| assert!(cx.global::<TestPetTones>().0.is_empty()));

            cx.deactivate_window();
            cx.run_until_parked();
            finish(cx);
            cx.update(|_, cx| assert_eq!(cx.global::<TestPetTones>().0, ["builtin:success"]));
        });
    }

    #[gpui::test]
    fn remote_pairing_modal_traps_keyboard_focus(cx: &mut TestAppContext) {
        use super::super::{CloseOverlay, Overlay};
        use crate::features::{
            remote,
            settings::{SettingsPage, SettingsView},
        };

        with_manual_workspace(cx, |workspace, _, cx| {
            workspace.update_in(cx, |ws, window, cx| {
                let view =
                    cx.new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                view.update(cx, |view, cx| {
                    view.navigate_to(SettingsPage::RemoteAccess, cx)
                });
                let observer = cx.observe(&view, |_, _, _| {});
                ws.overlay = Some((Overlay::Settings(view), observer));
                ws.focus.focus(window, cx);
                cx.bind_keys([gpui_kit::KeyBinding::new(
                    "escape",
                    CloseOverlay,
                    Some("GentleWorkspace"),
                )]);
                remote::open_test_qr(cx);
                cx.notify();
            });
            let focused = |cx: &mut gpui_kit::VisualTestContext| {
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.focused(cx).expect("a focused control")
                })
            };
            let background = focused(cx);
            let response = cx.update(|_, cx| remote::queue_test_pair_ask(cx));
            cx.run_until_parked();
            let initial = focused(cx);
            let mut step = |key| {
                cx.simulate_keystrokes(key);
                focused(cx)
            };

            let first = step("tab");
            let second = step("tab");
            let third = step("tab");
            assert_ne!(first, second);
            assert_eq!(third, first, "Tab must wrap within the pairing modal");
            assert_ne!(initial, background, "opening the modal must move focus");
            assert_eq!(initial, second, "modal must start on its first button");
            assert_eq!(step("shift-tab"), second);
            assert_eq!(step("shift-tab"), first);
            assert_eq!(step("shift-tab"), second);
            let enter = |cx: &mut gpui_kit::VisualTestContext| {
                let keystroke = cx.update(|_, cx| {
                    gpui_kit::Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap()
                });
                cx.simulate_event(gpui_kit::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            };
            let assert_restored = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    assert!(
                        window.is_action_available(&CloseOverlay, cx),
                        "Settings must still receive Escape after pairing ends"
                    );
                    assert_eq!(window.focused(cx).as_ref(), Some(&background));
                });
            };
            enter(cx);
            assert_eq!(response.try_recv(), Ok(false), "initial focus must be Deny");
            assert_restored(cx);

            let reopen = |cx: &mut gpui_kit::VisualTestContext| {
                let response = cx.update(|_, cx| {
                    remote::open_pairing(cx);
                    remote::queue_test_pair_ask(cx)
                });
                cx.run_until_parked();
                assert_eq!(focused(cx), second, "reopening must focus Deny again");
                response
            };
            let response = reopen(cx);
            cx.simulate_keystrokes("tab");
            focused(cx);
            enter(cx);
            assert_eq!(response.try_recv(), Ok(true), "other stop must be Allow");
            assert_restored(cx);

            let response = reopen(cx);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(
                    gentle_core::remote::pairing::CODE_LIFETIME_MS,
                ));
            assert_restored(cx);
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            );

            let response = reopen(cx);
            cx.update(|_, cx| remote::close_pairing(cx));
            assert_restored(cx);
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            );

            cx.update(|window, cx| window.blur(cx));
            let response = reopen(cx);
            cx.update(|_, cx| remote::close_pairing(cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert!(
                    window.is_action_available(&CloseOverlay, cx),
                    "Settings needs a fallback when there was no prior focus"
                );
            });
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            );

            let response = reopen(cx);
            cx.simulate_keystrokes("escape");
            cx.update(|_, cx| {
                assert!(workspace.read(cx).overlay.is_none());
                assert!(remote::pairing_url(cx).is_none());
            });
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            );
        });
    }

    #[gpui::test]
    fn remote_pairing_does_not_take_focus_from_a_window_dialog(cx: &mut TestAppContext) {
        use super::super::Overlay;
        use crate::features::{
            remote,
            settings::{SettingsPage, SettingsView},
        };
        use gpui_kit::component::WindowExt as _;

        with_manual_workspace(cx, |workspace, _, cx| {
            workspace.update_in(cx, |ws, window, cx| {
                let view =
                    cx.new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                view.update(cx, |view, cx| {
                    view.navigate_to(SettingsPage::RemoteAccess, cx)
                });
                let observer = cx.observe(&view, |_, _, _| {});
                ws.overlay = Some((Overlay::Settings(view), observer));
                remote::open_test_qr(cx);
                cx.notify();
                window.open_alert_dialog(cx, |alert, _, _| alert.title("Quit confirmation"));
            });
            let focused = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    assert!(window.has_active_dialog(cx));
                    window.focused(cx).expect("the alert has focus")
                })
            };
            let alert_focus = focused(cx);
            let response = cx.update(|_, cx| remote::queue_test_pair_ask(cx));
            assert_eq!(
                focused(cx),
                alert_focus,
                "pairing stole focus from the alert"
            );
            for key in ["tab", "shift-tab"] {
                cx.simulate_keystrokes(key);
                let target = focused(cx);
                cx.update(|window, _| assert!(alert_focus.contains(&target, window)));
            }
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            );
            cx.update(|window, cx| window.close_dialog(cx));
        });
    }

    #[gpui::test]
    fn settings_blur_does_not_focus_the_covered_terminal(cx: &mut TestAppContext) {
        use super::super::{Overlay, PaneFactories, PaneItem, PaneKind};
        use crate::features::settings::SettingsView;
        use gpui_kit::{FocusHandle, InteractiveElement as _, Render, div};
        use std::rc::Rc;

        struct FakeTerminal(FocusHandle);

        impl Render for FakeTerminal {
            fn render(
                &mut self,
                _: &mut Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                div().track_focus(&self.0)
            }
        }

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                cx.set_global(PaneFactories {
                    terminal: Some(Rc::new(|_, _, cx| {
                        let focus = cx.focus_handle();
                        PaneItem {
                            kind: PaneKind::Terminal,
                            view: cx.new(|_| FakeTerminal(focus.clone())).into(),
                            focus,
                            title: Rc::new(|_| "Fake terminal".into()),
                            unsaved: None,
                        }
                    })),
                    ..PaneFactories::get(cx)
                });
            });
            let terminal_focus = workspace.update_in(cx, |ws, window, cx| {
                ws.open_tab(
                    PaneKind::Terminal,
                    path.to_path_buf(),
                    None,
                    None,
                    window,
                    cx,
                );
                let focus = ws.panes[&ws.focused_pane().expect("terminal pane")]
                    .item
                    .focus
                    .clone();
                assert!(focus.is_focused(window));
                let view =
                    cx.new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                let observer = cx.observe(&view, |_, _, _| {});
                ws.overlay = Some((Overlay::Settings(view), observer));
                cx.notify();
                focus
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.blur(cx);
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(matches!(
                    workspace.read(cx).overlay,
                    Some((Overlay::Settings(_), _))
                ));
                assert!(
                    !terminal_focus.is_focused(window),
                    "deliberate Settings blur must not focus the covered terminal"
                );
            });
        });
    }

    #[gpui::test]
    fn replacing_pairing_with_sessions_preserves_escape(cx: &mut TestAppContext) {
        use super::super::{CloseOverlay, OpenSessions, Overlay};
        use crate::features::{
            remote,
            settings::{SettingsPage, SettingsView},
        };
        with_manual_workspace(cx, |workspace, _, cx| {
            let sessions_key = if cfg!(target_os = "macos") {
                "cmd-shift-o"
            } else {
                "ctrl-shift-o"
            };
            workspace.update_in(cx, |ws, window, cx| {
                let view =
                    cx.new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                view.update(cx, |view, cx| {
                    view.navigate_to(SettingsPage::RemoteAccess, cx)
                });
                remote::open_test_qr(cx);
                let observer = cx.observe(&view, |_, _, _| {});
                ws.overlay = Some((Overlay::Settings(view), observer));
                ws.focus.focus(window, cx);
                cx.bind_keys([
                    gpui_kit::KeyBinding::new(sessions_key, OpenSessions, Some("GentleWorkspace")),
                    gpui_kit::KeyBinding::new("escape", CloseOverlay, Some("GentleWorkspace")),
                ]);
                cx.notify();
            });
            cx.run_until_parked();
            let response = cx.update(|_, cx| remote::queue_test_pair_ask(cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert!(window.focused(cx).is_some());
                assert!(!workspace.read(cx).focus.is_focused(window));
            });

            cx.simulate_keystrokes(sessions_key);
            cx.run_until_parked();
            let focus_after_replacement = cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert!(matches!(
                    workspace.read(cx).overlay,
                    Some((Overlay::Sessions(_), _))
                ));
                assert!(remote::pairing_url(cx).is_none());
                window.focused(cx)
            });
            assert_eq!(
                response.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|_, cx| assert!(workspace.read(cx).overlay.is_none(), "Escape must close Sessions; focus after replacement: {focus_after_replacement:?}"));
        });
    }

    #[gpui::test]
    fn leaving_remote_access_invalidates_the_qr(cx: &mut TestAppContext) {
        use super::super::Overlay;
        use crate::features::{
            onboarding::OnboardingView,
            remote,
            settings::{SettingsPage, SettingsView},
        };

        with_manual_workspace(cx, |workspace, _, cx| {
            for replace in [false, true] {
                let released = workspace.update_in(cx, |ws, window, cx| {
                    let view = cx
                        .new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                    let observer = cx.observe(&view, |_, _, _| {});
                    ws.overlay = Some((Overlay::Settings(view.clone()), observer));
                    let released = view.downgrade();
                    let navigate = |page, cx: &mut gpui_kit::Context<Workspace>| {
                        view.update(cx, |view, cx| view.navigate_to(page, cx))
                    };

                    navigate(SettingsPage::RemoteAccess, cx);
                    remote::open_test_qr(cx);
                    if !replace {
                        let original = remote::pairing_url(cx).expect("open QR").to_owned();
                        navigate(SettingsPage::RemoteAccess, cx);
                        assert_eq!(remote::pairing_url(cx), Some(original.as_str()));
                        navigate(SettingsPage::Appearance, cx);
                        assert!(
                            remote::pairing_url(cx).is_none(),
                            "navigating away must close the QR"
                        );
                        navigate(SettingsPage::RemoteAccess, cx);
                        remote::open_pairing(cx);
                    }
                    assert!(remote::pairing_url(cx).is_some());

                    if replace {
                        let next = cx.new(OnboardingView::embedded);
                        let observer = cx.observe(&next, |_, _, _| {});
                        ws.overlay = Some((Overlay::Onboarding(next), observer));
                    } else {
                        ws.close_overlay(window, cx);
                        assert!(ws.overlay.is_none());
                    }
                    released
                });
                cx.update(|_, cx| {
                    assert!(
                        released.upgrade().is_none(),
                        "SettingsView is still retained"
                    );
                    assert!(
                        remote::pairing_url(cx).is_none(),
                        "removing Configuration (replace={replace}) must close the QR"
                    );
                });
            }
        });
    }

    #[gpui::test]
    fn pets_studio_opens_settings_on_osdy_pal(cx: &mut TestAppContext) {
        use super::super::Overlay;
        use crate::features::{pets, settings::SettingsView};
        use gpui_kit::{Modifiers, Point, ScrollDelta, ScrollEvent, point, px, size};

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.simulate_resize(size(px(1440.), px(1200.)));
            let view = cx.update(|window, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                workspace.update(cx, |ws, cx| {
                    let view = cx
                        .new(|cx| SettingsView::for_layout_test(workspace.clone(), ws, window, cx));
                    let observer = cx.observe(&view, |_, _, _| {});
                    ws.overlay = Some((Overlay::Settings(view.clone()), observer));
                    cx.notify();
                    view
                })
            });
            let body_scroll =
                cx.update(|_, cx| view.read(cx).body_scroll_for_layout_test().clone());
            let settle_entrance = |cx: &mut gpui_kit::VisualTestContext| {
                // The panel and ordinary page content slide into place on entry.
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(350));
                cx.update(|window, cx| {
                    let _ = window.draw(cx);
                });
            };
            let assert_at_top = |cx: &mut gpui_kit::VisualTestContext, transition| {
                assert_eq!(
                    body_scroll.offset(),
                    Point::default(),
                    "{transition}: body scroll offset"
                );
                settle_entrance(cx);
                let first = body_scroll.bounds_for_item(0).expect("first body element");
                assert_eq!(
                    first.top() + body_scroll.offset().y,
                    body_scroll.bounds().top(),
                    "{transition}: first element should start at the top of the body",
                );
            };
            cx.run_until_parked();
            settle_entrance(cx);
            let appearance_section = cx.debug_bounds("settings-panels-and-tabs").unwrap();
            assert!(cx.debug_bounds("settings-pet-section").is_none());
            let button = cx
                .debug_bounds("title-osdy-pal")
                .expect("Osdy Pal title-bar action");
            cx.simulate_click(button.center(), Modifiers::none());
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-page-osdy-pal").is_some());
            assert!(cx.debug_bounds("pets-stage-pose-idle").is_some());
            assert!(cx.debug_bounds("pets-library-selected-test-pet").is_some());
            assert!(cx.debug_bounds("settings-panels-and-tabs").is_none());
            assert!(cx.debug_bounds("pets-screen").is_none());

            click_pets(cx, "settings-nav-appearance");
            assert_at_top(cx, "Osdy Pal → Appearance");
            assert_eq!(
                cx.debug_bounds("settings-panels-and-tabs"),
                Some(appearance_section),
            );
            assert!(cx.debug_bounds("settings-pet-section").is_none());
            assert!(cx.debug_bounds("settings-page-osdy-pal").is_none());
            click_pets(cx, "settings-nav-osdy-pal");
            assert!(cx.debug_bounds("settings-page-osdy-pal").is_some());
            assert_at_top(cx, "Appearance → Osdy Pal");

            click_pets(cx, "settings-nav-appearance");
            cx.simulate_event(ScrollEvent {
                position: body_scroll.bounds().center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
                ..Default::default()
            });
            cx.run_until_parked();
            assert!(body_scroll.offset().y < px(0.), "Appearance should scroll");
            click_pets(cx, "settings-nav-general");
            assert_at_top(cx, "scrolled Appearance → General");

            workspace.update_in(cx, |ws, window, cx| {
                ws.run_palette_action(super::super::PaletteAction::OsdyPal, window, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-page-osdy-pal").is_some());
        });
    }

    fn click_pets(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) {
        if matches!(
            selector,
            "pets-delete" | "pets-export" | "pets-hide-included" | "pets-show-duodong"
        ) {
            // Management actions moved below poses or into the settings column.
            reveal_pets_control(cx, selector);
        }
        let target = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        cx.simulate_click(target.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
    }

    fn reveal_pets_control(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) {
        use gpui_kit::{ScrollDelta, ScrollEvent, point, px};
        let body = cx.debug_bounds("pets-settings-body").unwrap();
        let target = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        if target.top() < body.top() || target.bottom() > body.bottom() {
            cx.simulate_event(ScrollEvent {
                position: point(target.center().x, body.center().y),
                delta: ScrollDelta::Pixels(point(px(0.), body.center().y - target.center().y)),
                ..Default::default()
            });
            cx.run_until_parked();
        }
    }

    fn open_pets_studio(workspace: &Entity<Workspace>, cx: &mut gpui_kit::VisualTestContext) {
        use gpui_kit::{px, size};
        // Exercise the wide workbench by default; layout tests resize explicitly.
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.update(|window, cx| {
            let focus = workspace.read(cx).focus.clone();
            window.focus(&focus, cx);
            let _ = window.draw(cx);
            window.dispatch_action(Box::new(super::super::OpenOsdyPal), cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-page-osdy-pal").is_some());
    }

    #[gpui::test]
    fn pets_studio_selects_a_library_pet_and_isolates_preview_poses(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::PetState;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                pets::add_test_package(path, cx);
            });
            open_pets_studio(workspace, cx);
            assert!(cx.debug_bounds("pets-library-selected-test-pet").is_some());
            assert!(cx.debug_bounds("pets-stage-pose-idle").is_some());
            let real_pet = cx.debug_bounds("pet-overlay").expect("real pet");
            click_pets(cx, "pets-pose-running");
            assert!(cx.debug_bounds("pets-stage-pose-running").is_some());
            let sample = match crate::shared::i18n::language() {
                gentle_core::i18n::Language::Spanish => "pet-bubble:Trabajando…",
                gentle_core::i18n::Language::English => "pet-bubble:Working…",
            };
            assert!(cx.debug_bounds(sample).is_some());
            assert_eq!(cx.debug_bounds("pet-overlay"), Some(real_pet));
            workspace.read_with(cx, |ws, cx| {
                assert_eq!(ws.pet.read(cx).state_for_test(), PetState::Idle);
                assert_eq!(pets::settings(cx).pet.as_deref(), Some("test-pet"));
            });
            click_pets(cx, "pets-library-second-pet");
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet.as_deref(), Some("second-pet")));
            let saved =
                crate::shared::themes::read_key(&path.join("settings.json"), "pets").unwrap();
            assert_eq!(
                gentle_core::pets::Settings::from_json(&saved)
                    .pet
                    .as_deref(),
                Some("second-pet")
            );
        });
    }

    #[gpui_kit::test]
    fn pets_builtin_catalog_starts_off_and_exports_read_only_packages(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::{
            pet_archive,
            pets::{Cell, DeleteIdentity, PetError, PetLocation, PetSource, SpriteVersion},
        };

        with_manual_workspace(cx, |workspace, path, cx| {
            let settings = path.join("settings.json");
            let store = path.join("pets");
            let codex = path.join("codex-pets");
            let before = std::fs::read(&settings).ok();
            cx.update(|_, cx| pets::init_test_catalog(settings.clone(), cx));
            open_pets_studio(workspace, cx);
            let packages = cx.update(|_, cx| {
                assert!(!pets::settings(cx).enabled);
                assert_eq!(pets::settings(cx).pet, None);
                assert!(pets::sheet(cx).is_none());
                pets::packages(cx).to_vec()
            });
            assert_eq!(std::fs::read(&settings).ok(), before);
            assert!(cx.debug_bounds("pet-overlay").is_none());
            let mut previous_bottom = None;
            for (row, selected) in [
                ("pets-library-osdy-bit", "pets-library-selected-osdy-bit"),
                ("pets-library-pi", "pets-library-selected-pi"),
                ("pets-library-duodong", "pets-library-selected-duodong"),
                (
                    "pets-library-chaty-del-cafe",
                    "pets-library-selected-chaty-del-cafe",
                ),
            ] {
                let bounds = cx.debug_bounds(row).expect(row);
                if let Some(bottom) = previous_bottom {
                    assert!(bottom <= bounds.top(), "{row} is out of order");
                }
                previous_bottom = Some(bounds.bottom());
                assert!(cx.debug_bounds(selected).is_none(), "{selected}");
            }
            assert_eq!(
                packages
                    .iter()
                    .map(|pet| (pet.manifest.id.as_str(), pet.manifest.display_name.as_str()))
                    .collect::<Vec<_>>(),
                [
                    ("osdy-bit", "Osdy Bit"),
                    ("pi", "Pi"),
                    ("duodong", "Lilo"),
                    ("chaty-del-cafe", "Chaty")
                ]
            );
            assert!(cx.debug_bounds("pets-hide-included").is_none());
            click_pets(cx, "pets-export");
            assert!(!cx.did_prompt_for_new_path());
            assert_eq!(std::fs::read(&settings).ok(), before);

            click_pets(cx, "pets-library-duodong");
            assert!(cx.debug_bounds("pets-library-selected-duodong").is_some());
            assert!(cx.debug_bounds("pets-delete").is_none());
            assert!(cx.debug_bounds("pets-hide-included").is_some());
            cx.update(|_, cx| {
                assert!(!pets::settings(cx).enabled);
                assert_eq!(pets::settings(cx).pet.as_deref(), Some("duodong"));
            });
            click_pets(cx, "pets-export");
            assert!(cx.did_prompt_for_new_path());
            // The guarded archive API requires a path without symlink ancestors.
            let archive_dir = path.canonicalize().unwrap();
            for pet in packages {
                let id = &pet.manifest.id;
                assert_eq!(pet.source(), PetSource::Builtin);
                assert!(pet.dir().is_none());
                assert!(pet.spritesheet().is_none());
                assert_eq!(
                    DeleteIdentity::capture(&pet),
                    Err(PetError::Delete("not an imported companion".into()))
                );
                let PetLocation::Builtin(files) = pet.location else {
                    unreachable!()
                };
                let archive = archive_dir.join(format!("{id}.zip"));
                pet_archive::export_package(&pet, &archive).unwrap();
                let reimport =
                    pet_archive::import_archive(&archive, &archive_dir.join("round-trip")).unwrap();
                assert_eq!(reimport.manifest, pet.manifest);
                let expected = SpriteVersion::V2;
                assert_eq!(pet.manifest.version, expected, "included companion {id}");
                let sheet = reimport.spritesheet().unwrap();
                assert_eq!(
                    std::fs::read(reimport.dir().unwrap().join("pet.json")).unwrap(),
                    files.manifest.as_bytes()
                );
                assert_eq!(std::fs::read(&sheet).unwrap(), files.spritesheet);
                assert_eq!(
                    image::image_dimensions(&sheet).unwrap(),
                    expected.atlas_size()
                );

                cx.update(|_, cx| {
                    let mut settings = pets::settings(cx).clone();
                    settings.enabled = true;
                    settings.pet = Some(id.clone());
                    pets::set(settings, cx);
                });
                cx.run_until_parked();
                cx.update(|_, cx| {
                    let sheet = pets::sheet(cx).expect("embedded artwork decoded");
                    assert!(sheet.cell(Cell { column: 0, row: 0 }).is_some());
                    assert_eq!(
                        sheet.cell(Cell { column: 0, row: 9 }).is_some(),
                        expected == SpriteVersion::V2
                    );
                });
                assert!(cx.debug_bounds("pets-stage-pose-idle").is_some());
                assert!(cx.debug_bounds("pet-overlay").is_some());
            }
            assert!(!store.exists());
            assert!(!codex.exists());
        });
    }

    #[gpui_kit::test]
    fn pets_builtin_keeps_legacy_implicit_codex_selection(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::import_package;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            let settings = path.join("settings.json");
            cx.update(|_, cx| {
                pets::install_test_pet(settings.clone(), cx);
                pets::add_test_package(path, cx);
            });
            import_package(&path.join("source"), &path.join("codex-pets")).unwrap();
            let legacy = r#"{"pets":{"enabled":true}}"#;
            fs::write(&settings, legacy).unwrap();
            cx.update(|_, cx| pets::init_test_catalog(settings.clone(), cx));
            open_pets_studio(workspace, cx);

            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert!(cx.debug_bounds("pets-library-duodong").is_some());
            assert!(cx.debug_bounds("pets-library-selected-duodong").is_none());
            assert!(cx.debug_bounds("pets-hide-included").is_none());
            assert!(cx.debug_bounds("pets-delete-codex-hint").is_some());
            assert!(cx.debug_bounds("pet-overlay").is_some());
            cx.update(|_, cx| {
                assert!(pets::settings(cx).enabled);
                assert_eq!(pets::settings(cx).pet, None);
            });
            assert_eq!(fs::read_to_string(&settings).unwrap(), legacy);
        });
    }

    #[gpui_kit::test]
    fn pets_builtin_visibility_is_persisted_without_hiding_external_companions(
        cx: &mut TestAppContext,
    ) {
        use crate::features::pets;
        use gentle_core::pets::{PetSource, import_package};
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            let settings = path.join("settings.json");
            cx.update(|_, cx| {
                pets::install_test_pet(settings.clone(), cx);
                pets::add_test_package(path, cx);
            });
            let source = path.join("source");
            let manifest = fs::read_to_string(source.join("pet.json")).unwrap();
            let set_id = |id: &str, name: &str| {
                fs::write(
                    source.join("pet.json"),
                    manifest
                        .replace("second-pet", id)
                        .replace("Second Pet", name),
                )
                .unwrap();
            };
            let store = path.join("pets");
            set_id("pi", "Imported Pi");
            import_package(&source, &store).unwrap();
            let codex = path.join("codex-pets");
            set_id("duodong", "Codex Lilo");
            import_package(&source, &codex).unwrap();
            set_id("pi", "Codex Pi");
            import_package(&source, &codex).unwrap();
            set_id("skelly", "Imported Skelly");
            import_package(&source, &store).unwrap();
            set_id("codex-puppy", "Codex Puppy");
            import_package(&source, &codex).unwrap();
            let files = [
                store.join("pi/pet.json"),
                store.join("pi/atlas.png"),
                codex.join("pi/pet.json"),
                codex.join("pi/atlas.png"),
                codex.join("duodong/pet.json"),
                codex.join("duodong/atlas.png"),
                store.join("skelly/pet.json"),
                store.join("skelly/atlas.png"),
                codex.join("codex-puppy/pet.json"),
                codex.join("codex-puppy/atlas.png"),
            ];
            let before = files.each_ref().map(|file| fs::read(file).unwrap());
            fs::write(
                &settings,
                r#"{"pets":{"hiddenBuiltins":["skelly","codex-puppy"]}}"#,
            )
            .unwrap();
            cx.update(|_, cx| pets::init_test_catalog(settings.clone(), cx));
            open_pets_studio(workspace, cx);
            let sources = |cx: &mut gpui_kit::VisualTestContext, id: &str| {
                cx.update(|_, cx| {
                    pets::packages(cx)
                        .iter()
                        .filter(|pet| pet.manifest.id == id)
                        .map(|pet| (pet.source(), pet.manifest.display_name.clone()))
                        .collect::<Vec<_>>()
                })
            };
            assert_eq!(
                sources(cx, "pi"),
                [(PetSource::Imported, "Imported Pi".into())]
            );
            assert_eq!(
                sources(cx, "duodong"),
                [(PetSource::Builtin, "Lilo".into())]
            );
            click_pets(cx, "pets-library-duodong");
            click_pets(cx, "pets-hide-included");
            assert_eq!(
                sources(cx, "duodong"),
                [(PetSource::Codex, "Codex Lilo".into())]
            );
            assert_eq!(
                sources(cx, "pi"),
                [(PetSource::Imported, "Imported Pi".into())]
            );
            assert!(cx.debug_bounds("pets-library-selected-duodong").is_some());
            click_pets(cx, "pets-library-pi");
            assert!(cx.debug_bounds("pets-library-selected-pi").is_some());
            cx.update(|_, cx| pets::init_test_catalog(settings.clone(), cx));
            cx.run_until_parked();
            assert_eq!(
                sources(cx, "duodong"),
                [(PetSource::Codex, "Codex Lilo".into())]
            );
            assert!(cx.debug_bounds("pets-library-selected-pi").is_some());
            click_pets(cx, "pets-show-duodong");
            assert_eq!(
                sources(cx, "duodong"),
                [(PetSource::Builtin, "Lilo".into())]
            );
            assert!(cx.debug_bounds("pets-library-selected-pi").is_some());
            assert!(cx.debug_bounds("pets-library-selected-duodong").is_none());
            cx.update(|_, cx| pets::init_test_catalog(settings, cx));
            cx.run_until_parked();
            assert_eq!(
                sources(cx, "duodong"),
                [(PetSource::Builtin, "Lilo".into())]
            );

            assert_eq!(
                sources(cx, "skelly"),
                [(PetSource::Imported, "Imported Skelly".into())]
            );
            assert_eq!(
                sources(cx, "codex-puppy"),
                [(PetSource::Codex, "Codex Puppy".into())]
            );
            for selector in ["pets-show-skelly", "pets-show-codex-puppy"] {
                assert!(cx.debug_bounds(selector).is_none());
            }
            click_pets(cx, "pets-library-skelly");
            assert!(cx.debug_bounds("pets-delete").is_some());
            click_pets(cx, "pets-library-codex-puppy");
            assert!(cx.debug_bounds("pets-delete-codex-hint").is_some());
            assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
        });
    }

    fn open_imported_companions(
        workspace: &Entity<Workspace>,
        path: &std::path::Path,
        cx: &mut gpui_kit::VisualTestContext,
        with_fallback: bool,
    ) {
        use crate::features::pets;
        use gentle_core::pets::import_package;
        use std::fs;

        cx.update(|_, cx| {
            pets::install_test_pet(path.join("settings.json"), cx);
            pets::add_test_package(path, cx);
            let source = path.join("source");
            let store = path.join("pets");
            import_package(&source, &store).unwrap();
            if with_fallback {
                let manifest = fs::read_to_string(source.join("pet.json")).unwrap();
                fs::write(
                    source.join("pet.json"),
                    manifest
                        .replace("second-pet", "first-pet")
                        .replace("Second Pet", "First Pet"),
                )
                .unwrap();
                import_package(&source, &store).unwrap();
            }
            pets::rescan(cx);
        });
        cx.run_until_parked();
        open_pets_studio(workspace, cx);
        click_pets(cx, "pets-library-second-pet");
    }

    #[gpui::test]
    fn pets_studio_confirmed_delete_updates_selection_overlay_and_saved_settings(
        cx: &mut TestAppContext,
    ) {
        use crate::features::pets;
        use gentle_core::pets::Settings;

        with_manual_workspace(cx, |workspace, path, cx| {
            open_imported_companions(workspace, path, cx, true);
            assert!(cx.debug_bounds("pet-overlay").is_some());
            let removed = path.join("pets/second-pet");
            let remaining = path.join("pets/first-pet");
            click_pets(cx, "pets-delete");
            assert!(removed.is_dir());
            click_pets(cx, "pets-delete-confirm");
            assert!(!removed.exists());
            assert!(remaining.join("pet.json").is_file());
            assert!(cx.debug_bounds("pets-library-selected-first-pet").is_some());
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet.as_deref(), Some("first-pet")));
            assert!(cx.debug_bounds("pet-overlay").is_some());
            let saved =
                crate::shared::themes::read_key(&path.join("settings.json"), "pets").unwrap();
            assert_eq!(
                Settings::from_json(&saved).pet.as_deref(),
                Some("first-pet")
            );

            // Removing the last external companion clears the selection, even
            // though included companions are still in the library.
            click_pets(cx, "pets-delete");
            click_pets(cx, "pets-delete-confirm");
            assert!(!remaining.exists());
            assert!(cx.debug_bounds("pets-library-duodong").is_some());
            assert!(cx.debug_bounds("pets-library-selected-duodong").is_none());
            assert!(cx.debug_bounds("pet-overlay").is_none());
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet, None));
            let saved =
                crate::shared::themes::read_key(&path.join("settings.json"), "pets").unwrap();
            assert_eq!(Settings::from_json(&saved).pet, None);
        });
    }

    #[gpui::test]
    fn pets_studio_stale_confirmation_keeps_a_case_equivalent_replacement(cx: &mut TestAppContext) {
        use gentle_core::pets::import_package;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            open_imported_companions(workspace, path, cx, false);
            let settings = path.join("settings.json");
            let before_settings = fs::read(&settings).unwrap();
            let source = path.join("source");
            let manifest_path = source.join("pet.json");
            let original = fs::read_to_string(&manifest_path).unwrap();
            let case_replacement = original
                .replace("second-pet", "SECOND-PET")
                .replace("Second Pet", "Replacement Pet");
            // Whitespace preserves every parsed field but changes the byte hash.
            for replacement in [format!("{original}\n"), case_replacement] {
                click_pets(cx, "pets-delete");
                assert!(cx.debug_bounds("pets-delete-confirm").is_some());
                fs::write(&manifest_path, replacement).unwrap();
                let pet = import_package(&source, &path.join("pets")).unwrap();
                assert_eq!(pet.dir().unwrap(), path.join("pets/second-pet"));
                let files = [
                    pet.dir().unwrap().join("pet.json"),
                    pet.spritesheet().unwrap(),
                ];
                let before = files.each_ref().map(|file| fs::read(file).unwrap());

                click_pets(cx, "pets-delete-confirm");

                assert_eq!(
                    files.each_ref().map(|file| fs::read(file).ok()),
                    before.map(Some)
                );
                assert_eq!(fs::read(&settings).unwrap(), before_settings);
                assert_eq!(fs::read_dir(path.join("pets")).unwrap().count(), 1);
                assert!(cx.debug_bounds("pets-delete-error").is_some());
                assert!(cx.debug_bounds("pets-delete-confirm").is_none());
            }
        });
    }

    #[gpui::test]
    fn pets_studio_stale_confirmation_keeps_an_artwork_only_replacement(cx: &mut TestAppContext) {
        use gentle_core::pets::{SpriteVersion, import_package};
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            open_imported_companions(workspace, path, cx, true);
            let store = path.join("pets");
            let settings = path.join("settings.json");
            let before_settings = fs::read(&settings).unwrap();
            let files = [
                store.join("first-pet/pet.json"),
                store.join("first-pet/atlas.png"),
                store.join("second-pet/pet.json"),
                store.join("second-pet/atlas.png"),
            ];
            let [sibling_manifest, sibling_sheet, manifest, original_sheet] =
                files.each_ref().map(|file| fs::read(file).unwrap());
            click_pets(cx, "pets-delete");
            assert!(cx.debug_bounds("pets-delete-confirm").is_some());

            let source = path.join("source");
            fs::write(source.join("pet.json"), &manifest).unwrap();
            let (width, height) = SpriteVersion::V1.atlas_size();
            let mut sheet = image::RgbaImage::new(width, height);
            sheet.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
            sheet.save(source.join("atlas.png")).unwrap();
            let replacement = import_package(&source, &store).unwrap();
            assert_eq!(replacement.dir().unwrap(), store.join("second-pet"));
            assert_eq!(replacement.manifest.id, "second-pet");
            let replacement_sheet = fs::read(source.join("atlas.png")).unwrap();
            assert_ne!(replacement_sheet, original_sheet);
            let before = [sibling_manifest, sibling_sheet, manifest, replacement_sheet];
            assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);

            click_pets(cx, "pets-delete-confirm");

            for (file, bytes) in files.iter().zip(before) {
                let after =
                    fs::read(file).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
                assert!(after == bytes, "changed {}", file.display());
            }
            assert_eq!(fs::read(&settings).unwrap(), before_settings);
            assert_eq!(fs::read_dir(&store).unwrap().count(), 2);
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert!(cx.debug_bounds("pets-delete-error").is_some());
            assert!(cx.debug_bounds("pets-delete-confirm").is_none());
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn pets_studio_delete_refuses_canonical_codex_overlap(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::{fs, os::unix::fs::symlink};

        with_manual_workspace(cx, |workspace, path, cx| {
            let outside = path.join("outside");
            let alias = path.join("alias");
            fs::create_dir(&outside).unwrap();
            symlink(&outside, &alias).unwrap();
            open_imported_companions(workspace, &alias, cx, false);

            let store = outside.join("pets");
            let package = store.join("second-pet");
            let files = [package.join("pet.json"), package.join("atlas.png")];
            let before = files.each_ref().map(|file| fs::read(file).unwrap());
            let settings = outside.join("settings.json");
            let before_settings = fs::read(&settings).unwrap();
            // The app store equals, is inside, or contains a Codex store.
            for root in [store.clone(), outside, package] {
                cx.update(|_, cx| pets::set_test_codex_dir(root, cx));
                click_pets(cx, "pets-delete");
                assert!(cx.debug_bounds("pets-delete-confirm").is_some());
                click_pets(cx, "pets-delete-confirm");

                assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
                assert_eq!(fs::read(&settings).unwrap(), before_settings);
                assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
                assert!(cx.debug_bounds("pets-delete-error").is_some());
                assert!(cx.debug_bounds("pets-delete-confirm").is_none());
            }
        });
    }

    #[gpui::test]
    fn pets_studio_cancelled_delete_keeps_the_package_and_selection(cx: &mut TestAppContext) {
        use crate::features::pets;

        with_manual_workspace(cx, |workspace, path, cx| {
            open_imported_companions(workspace, path, cx, false);
            let stored = path.join("pets/second-pet/pet.json");
            let before = std::fs::read(&stored).unwrap();
            click_pets(cx, "pets-delete");
            click_pets(cx, "pets-delete-cancel");
            assert!(cx.debug_bounds("pets-delete-confirm").is_none());
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert_eq!(std::fs::read(stored).unwrap(), before);
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet.as_deref(), Some("second-pet")));
        });
    }

    #[gpui::test]
    fn pets_studio_cannot_delete_a_codex_companion(cx: &mut TestAppContext) {
        use crate::features::pets;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                pets::add_test_package(path, cx);
            });
            open_pets_studio(workspace, cx);
            click_pets(cx, "pets-library-second-pet");
            let stored = path.join("source/pet.json");
            let before = std::fs::read(&stored).unwrap();
            assert!(cx.debug_bounds("pets-delete-codex-hint").is_some());
            click_pets(cx, "pets-delete");
            assert!(cx.debug_bounds("pets-delete-confirm").is_none());
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert_eq!(std::fs::read(stored).unwrap(), before);
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet.as_deref(), Some("second-pet")));
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn pets_studio_delete_reports_a_linked_entry_and_keeps_the_package(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            open_imported_companions(workspace, path, cx, false);
            let outside = path.join("source");
            let package = path.join("pets/second-pet");
            let before = fs::read(outside.join("pet.json")).unwrap();
            std::os::unix::fs::symlink(&outside, package.join("linked")).unwrap();
            click_pets(cx, "pets-delete");
            click_pets(cx, "pets-delete-confirm");
            assert!(cx.debug_bounds("pets-delete-error").is_some());
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert!(package.join("pet.json").is_file());
            assert_eq!(fs::read(outside.join("pet.json")).unwrap(), before);
            cx.update(|_, cx| assert_eq!(pets::settings(cx).pet.as_deref(), Some("second-pet")));
        });
    }

    #[gpui::test]
    fn pets_studio_import_offers_only_the_folder_picker(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::i18n::with_test_language;
        use gentle_core::i18n::Language;

        with_test_language(Language::English, || {
            with_manual_workspace(cx, |workspace, path, cx| {
                let settings = path.join("settings.json");
                cx.update(|_, cx| pets::init_test_catalog(settings.clone(), cx));
                open_pets_studio(workspace, cx);
                click_pets(cx, "pets-import");
                assert!(cx.debug_bounds("Folder").is_some());
                assert!(
                    cx.debug_bounds("Contains pet.json and its spritesheet.")
                        .is_some()
                );
                assert!(cx.debug_bounds("pets-import-zip").is_none());
                assert!(cx.debug_bounds("ZIP file").is_none());
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                assert!(cx.did_prompt_for_paths());
                cx.simulate_path_prompt_response(|options| {
                    assert_eq!(options.prompt.as_deref(), Some("Folder"));
                    assert!(options.directories && !options.files && !options.multiple);
                    None
                });
                cx.run_until_parked();
                assert!(cx.debug_bounds("Folder").is_none());
                assert!(!settings.exists());
                assert!(!path.join("pets").exists());
                cx.update(|_, cx| {
                    assert!(!pets::settings(cx).enabled);
                    assert!(pets::settings(cx).pet.is_none());
                });
            });
        });
    }

    #[gpui::test]
    fn pets_studio_previews_an_explicit_selection_while_live_pal_is_off(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::i18n::t;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            let settings = path.join("settings.json");
            cx.update(|_, cx| {
                pets::init_test_catalog(settings.clone(), cx);
                #[cfg(any(target_os = "macos", windows))]
                pets::desktop::init(cx);
            });
            open_pets_studio(workspace, cx);
            let empty = t("Choose a companion to preview its poses.");
            let empty_before_selection = cx.debug_bounds(empty);
            assert!(cx.debug_bounds("pets-stage-artwork").is_none());
            assert!(!settings.exists());

            let assert_off = |cx: &mut gpui_kit::VisualTestContext| {
                assert!(cx.debug_bounds("pet-overlay").is_none());
                cx.update(|_, cx| {
                    assert!(!pets::settings(cx).enabled);
                    assert_eq!(pets::settings(cx).pet.as_deref(), Some("pi"));
                    #[cfg(any(target_os = "macos", windows))]
                    assert!(
                        cx.windows()
                            .iter()
                            .all(|window| !pets::is_desktop_window(*window, cx))
                    );
                });
            };
            click_pets(cx, "pets-library-pi");
            assert_off(cx);
            assert!(cx.debug_bounds("pets-stage-pose-idle").is_some());
            assert!(cx.debug_bounds("pets-stage-artwork").is_some());
            assert!(empty_before_selection.is_some());
            assert!(cx.debug_bounds(empty).is_none());
            let saved_off = fs::read(&settings).unwrap();
            click_pets(cx, "pets-pose-running");
            assert!(cx.debug_bounds("pets-stage-pose-running").is_some());
            assert!(cx.debug_bounds("pets-stage-artwork").is_some());
            assert_off(cx);
            assert_eq!(fs::read(&settings).unwrap(), saved_off);

            for enabled in [true, false] {
                cx.update(|_, cx| {
                    let mut settings = pets::settings(cx).clone();
                    settings.enabled = enabled;
                    pets::set(settings, cx);
                });
                cx.run_until_parked();
                assert_eq!(cx.debug_bounds("pet-overlay").is_some(), enabled);
                assert!(cx.debug_bounds("pets-stage-artwork").is_some());
            }
            assert_off(cx);
            assert_eq!(fs::read(&settings).unwrap(), saved_off);
        });
    }

    #[gpui::test]
    fn pets_studio_rejects_invalid_folder_without_changing_the_store(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            let store = path.join("pets");
            fs::create_dir(&store).unwrap();
            fs::write(store.join("existing"), b"untouched").unwrap();
            let invalid = path.join("invalid");
            fs::create_dir(&invalid).unwrap();
            fs::write(invalid.join("pet.json"), b"{}").unwrap();
            let before = cx.update(|_, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                pets::settings(cx).clone()
            });
            open_pets_studio(workspace, cx);
            click_pets(cx, "pets-import");
            click_pets(cx, "pets-import-folder");
            assert!(cx.did_prompt_for_paths());
            cx.simulate_path_prompt_response(|options| {
                assert!(!options.files && options.directories && !options.multiple);
                Some(vec![invalid])
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("pets-import-error").is_some());
            cx.update(|_, cx| assert_eq!(pets::settings(cx), &before));
            assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
            assert_eq!(fs::read(store.join("existing")).unwrap(), b"untouched");
            assert!(!path.join("settings.json").exists());
        });
    }

    /// One ZIP per collection companion, built like the published release assets.
    fn collection_zips(path: &std::path::Path) -> std::collections::HashMap<String, Vec<u8>> {
        use crate::features::pets;
        use gentle_core::{pet_archive, pets::SpriteVersion};

        let (width, height) = SpriteVersion::V1.atlas_size();
        // The guarded archive API requires a path without symlink ancestors.
        let path = path.canonicalize().unwrap();
        pets::COLLECTION_IDS
            .iter()
            .map(|id| {
                let dir = path.join("release").join(id);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(
                    dir.join("pet.json"),
                    format!(
                        r#"{{"id":"{id}","displayName":"{id}","spriteVersionNumber":1,"spritesheetPath":"atlas.png"}}"#
                    ),
                )
                .unwrap();
                image::RgbaImage::new(width, height)
                    .save(dir.join("atlas.png"))
                    .unwrap();
                let package =
                    gentle_core::pets::load_package(&dir, gentle_core::pets::PetSource::Codex)
                        .unwrap();
                let zip = path.join("release").join(format!("{id}.zip"));
                pet_archive::export_package(&package, &zip).unwrap();
                (pets::collection_url(id), std::fs::read(zip).unwrap())
            })
            .collect()
    }

    #[gpui::test]
    fn pets_studio_workbench_collection_modal_can_be_cancelled(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        with_manual_workspace(cx, |workspace, path, cx| {
            let requests = Arc::new(AtomicUsize::new(0));
            let seen = requests.clone();
            cx.update(|_, cx| {
                pets::init_test_catalog(path.join("settings.json"), cx);
                cx.set_global(pets::TestFetch(Arc::new(move |_| {
                    seen.fetch_add(1, Ordering::Relaxed);
                    Err("unexpected download".into())
                })));
            });
            open_pets_studio(workspace, cx);
            let import = cx.debug_bounds("pets-import").unwrap();
            let create = cx.debug_bounds("pets-create").unwrap();
            let collection = cx
                .debug_bounds("pets-collection-open")
                .expect("Leasing TI toolbar action");
            let toolbar = cx.debug_bounds("pets-toolbar").unwrap();
            for button in [import, collection, create] {
                assert_pet_inside(button, toolbar);
            }
            assert!(import.right() < collection.left() && collection.right() < create.left());
            assert!(cx.debug_bounds("pets-collection-card").is_none());
            assert!(cx.debug_bounds("pets-download-collection").is_none());
            click_pets(cx, "pets-collection-open");
            assert!(cx.debug_bounds("pets-collection-member-list").is_some());
            for name in [
                "Ada", "Daniela", "Edgardo", "Fabiola", "Gabriel", "Jeanine", "Juan", "Lisha",
                "Mario", "Maryury", "Nohelia", "Osdy", "Romario", "Udaldo",
            ] {
                assert!(cx.debug_bounds(name).is_some(), "missing {name}");
            }
            assert!(cx.debug_bounds("pets-download-collection").is_some());
            click_pets(cx, "pets-collection-cancel");
            assert!(cx.debug_bounds("pets-collection-member-list").is_none());
            assert!(cx.debug_bounds("pets-download-collection").is_none());
            assert!(cx.debug_bounds("pets-import-error").is_none());
            assert!(cx.debug_bounds("pets-import-success").is_none());
            assert_eq!(requests.load(Ordering::Relaxed), 0);
            assert!(!path.join("pets").exists());
            assert!(!path.join("settings.json").exists());
        });
    }

    #[gpui::test]
    fn pets_studio_workbench_shows_idle_thumbnails_and_a_fallback(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::fs;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| pets::init_test_catalog(path.join("settings.json"), cx));
            cx.run_until_parked();
            cx.update(|_, cx| {
                pets::add_test_package(path, cx);
                // Keep the package in the library but make its art unreadable.
                fs::write(path.join("source/atlas.png"), b"not an image").unwrap();
            });
            open_pets_studio(workspace, cx);
            let row = cx.debug_bounds("pets-library-pi").unwrap();
            assert_pet_inside(
                cx.debug_bounds("pets-thumb-pi")
                    .expect("decoded idle thumbnail for an unselected Pal"),
                row,
            );
            assert!(cx.debug_bounds("pets-stage-artwork").is_none());
            let fallback_row = cx.debug_bounds("pets-library-second-pet").unwrap();
            assert_pet_inside(
                cx.debug_bounds("pets-thumb-fallback-second-pet")
                    .expect("fallback icon"),
                fallback_row,
            );
            assert!(cx.debug_bounds("pets-thumb-second-pet").is_none());
        });
    }

    #[gpui::test]
    fn pets_studio_workbench_library_rescan_fits_its_header(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::i18n::with_test_language;
        use gentle_core::i18n::Language;

        with_test_language(Language::Spanish, || {
            with_manual_workspace(cx, |workspace, path, cx| {
                cx.update(|_, cx| pets::init_test_catalog(path.join("settings.json"), cx));
                open_pets_studio(workspace, cx);
                let header = cx.debug_bounds("pets-library-header").unwrap();
                let rescan = cx.debug_bounds("pets-rescan").unwrap();
                assert_pet_inside(rescan, header);
                click_pets(cx, "pets-rescan");
                assert!(cx.debug_bounds("pets-library-pi").is_some());
            });
        });
    }

    #[gpui::test]
    fn pets_studio_workbench_scrolls_only_the_wide_library(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gpui_kit::{ScrollDelta, ScrollEvent, point, px, size};
        use std::sync::Arc;

        with_manual_workspace(cx, |workspace, path, cx| {
            let zips = collection_zips(path);
            cx.update(|_, cx| {
                pets::init_test_catalog(path.join("settings.json"), cx);
                cx.set_global(pets::TestFetch(Arc::new(move |url| Ok(zips[url].clone()))));
            });
            open_pets_studio(workspace, cx);
            cx.simulate_resize(size(px(1440.), px(900.)));
            cx.run_until_parked();
            click_pets(cx, "pets-collection-open");
            click_pets(cx, "pets-download-collection");
            let preview = cx.debug_bounds("pets-stage-well").unwrap();
            let slider = cx.debug_bounds("pets-size-slider").unwrap();
            let toolbar = cx.debug_bounds("pets-toolbar").unwrap();
            let roster = cx
                .debug_bounds("pets-library-scroll")
                .expect("library viewport");
            let last = "pets-library-udaldo-chibi";
            let last_before = cx.debug_bounds(last).unwrap();
            for _ in 0..2 {
                cx.simulate_event(ScrollEvent {
                    position: roster.center(),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-1600.))),
                    ..Default::default()
                });
                cx.run_until_parked();
                assert_eq!(cx.debug_bounds("pets-stage-well"), Some(preview));
                assert_eq!(cx.debug_bounds("pets-size-slider"), Some(slider));
                assert_eq!(cx.debug_bounds("pets-toolbar"), Some(toolbar));
            }
            let last_after = cx.debug_bounds(last).unwrap();
            assert!(last_before.top() >= roster.bottom());
            assert!(last_after.top() < last_before.top());
            assert_pet_inside(last_after, roster);
        });
    }

    #[gpui::test]
    fn pets_studio_workbench_keeps_controls_visible_and_preview_large(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};

        with_manual_workspace(cx, |workspace, path, cx| {
            install_max_size_pet(path, cx);
            open_pets_studio(workspace, cx);
            let viewport = size(px(1440.), px(900.));
            cx.simulate_resize(viewport);
            cx.run_until_parked();
            let well = cx.debug_bounds("pets-stage-well").unwrap();
            let sprite = cx.debug_bounds("pets-stage-artwork").unwrap();
            // At 150%, the old stage fits a 192:208 sprite, capped by its
            // 1.65x ceiling and 40% of the viewport minus the bubble/padding.
            let before = (viewport.height * 0.4 - px(64.)).min(px(312.) * 1.65);
            assert!(sprite.size.height >= before - px(1.));
            assert!(well.size.height >= px(288.).min(viewport.height * 0.4));
            let slider = cx.debug_bounds("pets-size-slider").unwrap();
            assert!(
                slider.left() > well.right(),
                "settings are not beside the preview"
            );
            let body = cx
                .debug_bounds("pets-settings-body")
                .expect("settings viewport");
            for id in [
                "pets-enabled",
                "pets-size-slider",
                "pets-messages",
                "pets-sound",
            ] {
                assert_pet_inside(cx.debug_bounds(id).expect(id), body);
            }
            #[cfg(any(target_os = "macos", windows))]
            assert_pet_inside(cx.debug_bounds("pets-place").unwrap(), body);

            // At the wide breakpoint, the previous 960px Settings panel
            // could give the preview 372px of width. A tall window makes the
            // width limit, rather than the height limit, observable.
            cx.simulate_resize(size(px(1280.), px(1200.)));
            cx.run_until_parked();
            assert!(cx.debug_bounds("pets-stage-artwork").unwrap().size.width >= px(371.));
            cx.simulate_resize(size(px(1440.), px(480.)));
            cx.run_until_parked();
            reveal_pets_control(cx, "pets-sound");
            assert_pet_inside(
                cx.debug_bounds("pets-sound").unwrap(),
                cx.debug_bounds("pets-settings-body").unwrap(),
            );
        });
    }

    #[gpui::test]
    fn pets_studio_workbench_stacks_and_scrolls_as_one_page(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::PetSize;
        use gpui_kit::{ScrollDelta, ScrollEvent, point, px, size};

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| pets::init_test_catalog(path.join("settings.json"), cx));
            open_pets_studio(workspace, cx);
            cx.simulate_resize(size(px(720.), px(480.)));
            cx.run_until_parked();
            reveal_pets_control(cx, "pets-library-osdy-bit");
            let toolbar = cx.debug_bounds("pets-toolbar").unwrap();
            let row = cx.debug_bounds("pets-library-osdy-bit").unwrap();
            let preview = cx.debug_bounds("pets-stage-well").unwrap();
            let slider = cx.debug_bounds("pets-size-slider").unwrap();
            assert!(row.bottom() < preview.top() && preview.bottom() < slider.top());
            let body = cx.debug_bounds("pets-settings-body").unwrap();
            assert_pet_inside(row, body);
            cx.simulate_event(ScrollEvent {
                position: row.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-110.))),
                ..Default::default()
            });
            cx.run_until_parked();
            let advance = preview.top() - cx.debug_bounds("pets-stage-well").unwrap().top();
            assert!(advance > px(0.));
            assert_eq!(cx.debug_bounds("pets-toolbar"), Some(toolbar));
            for id in ["pets-import", "pets-collection-open", "pets-create"] {
                assert_pet_inside(cx.debug_bounds(id).unwrap(), toolbar);
            }
            assert_eq!(
                row.top() - cx.debug_bounds("pets-library-osdy-bit").unwrap().top(),
                advance
            );

            cx.simulate_event(ScrollEvent {
                position: body.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-2400.))),
                ..Default::default()
            });
            cx.run_until_parked();
            assert_pet_inside(cx.debug_bounds("pets-sound").unwrap(), body);
            reveal_pets_control(cx, "pets-size-large");
            assert_pet_inside(cx.debug_bounds("pets-size-large").unwrap(), body);
            click_pets(cx, "pets-size-large");
            cx.update(|_, cx| assert_eq!(pets::settings(cx).size, PetSize::LARGE));
        });
    }

    #[gpui::test]
    fn pets_studio_downloads_the_whole_collection(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::sync::{Arc, Mutex};

        with_manual_workspace(cx, |workspace, path, cx| {
            let zips = collection_zips(path);
            let requested = Arc::new(Mutex::new(Vec::new()));
            let seen = requested.clone();
            cx.update(|_, cx| {
                pets::init_test_catalog(path.join("settings.json"), cx);
                cx.set_global(pets::TestFetch(Arc::new(move |url: &str| {
                    seen.lock().unwrap().push(url.to_owned());
                    Ok(zips[url].clone())
                })));
            });
            open_pets_studio(workspace, cx);
            click_pets(cx, "pets-collection-open");
            click_pets(cx, "pets-download-collection");
            cx.run_until_parked();
            assert_eq!(
                *requested.lock().unwrap(),
                pets::COLLECTION_IDS
                    .iter()
                    .map(|id| format!(
                        "https://github.com/OsdyOrtiz/osdy-code-desktop/releases/download/pals-leasing-ti-v1/{id}.zip"
                    ))
                    .collect::<Vec<_>>()
            );
            assert!(cx.debug_bounds("pets-import-success").is_some());
            assert!(
                cx.debug_bounds("The Leasing TI collection was added: 14 companions.")
                    .is_some()
            );
            for id in pets::COLLECTION_IDS {
                assert!(
                    path.join("pets").join(id).join("pet.json").is_file(),
                    "{id}"
                );
                assert!(
                    cx.debug_bounds(format!("pets-library-{id}").leak())
                        .is_some(),
                    "{id}"
                );
            }
            cx.update(|_, cx| {
                // Downloading installs; it doesn't pick or turn on a companion.
                assert!(!pets::settings(cx).enabled);
                assert_eq!(pets::settings(cx).pet, None);
            });
        });
    }

    #[gpui::test]
    fn pets_studio_reports_a_partial_collection_download(cx: &mut TestAppContext) {
        use crate::features::pets;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        with_manual_workspace(cx, |workspace, path, cx| {
            let zips = collection_zips(path);
            let failed_requests = Arc::new(AtomicUsize::new(0));
            let seen = failed_requests.clone();
            cx.update(|_, cx| {
                pets::init_test_catalog(path.join("settings.json"), cx);
                cx.set_global(pets::TestFetch(Arc::new(move |url: &str| {
                    if url.ends_with("/juan-chibi.zip") {
                        seen.fetch_add(1, Ordering::Relaxed);
                        Err("HTTP 404 Not Found".to_owned())
                    } else {
                        Ok(zips[url].clone())
                    }
                })));
            });
            open_pets_studio(workspace, cx);
            click_pets(cx, "pets-collection-open");
            click_pets(cx, "pets-download-collection");
            cx.run_until_parked();
            assert!(cx.debug_bounds("pets-import-error").is_some());
            assert!(
                cx.debug_bounds(
                    "13 of 14 Leasing TI companions were installed. juan-chibi: HTTP 404 Not Found"
                )
                .is_some()
            );
            assert!(!path.join("pets/juan-chibi").exists());
            assert!(path.join("pets/ada-chibi/pet.json").is_file());
            assert!(cx.debug_bounds("pets-library-ada-chibi").is_some());
            assert_eq!(failed_requests.load(Ordering::Relaxed), 1);
            click_pets(cx, "pets-collection-open");
            click_pets(cx, "pets-download-collection");
            assert_eq!(failed_requests.load(Ordering::Relaxed), 2);
        });
    }

    #[gpui::test]
    fn pets_studio_retains_folder_import(cx: &mut TestAppContext) {
        use crate::features::pets;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                pets::install_test_pet(path.join("settings.json"), cx);
                pets::add_test_package(path, cx);
            });
            open_pets_studio(workspace, cx);
            click_pets(cx, "pets-import");
            click_pets(cx, "pets-import-folder");
            assert!(cx.did_prompt_for_paths());
            cx.simulate_path_prompt_response(|options| {
                assert!(!options.files && options.directories && !options.multiple);
                Some(vec![path.join("source")])
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("pets-import-success").is_some());
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_some()
            );
            assert!(path.join("pets/second-pet/pet.json").is_file());
            assert!(path.join("pets/second-pet/atlas.png").is_file());
        });
    }

    #[gpui::test]
    fn pets_studio_does_not_import_a_dropped_zip(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::i18n::t;
        use gpui_kit::{ExternalPaths, FileDropEvent};

        with_manual_workspace(cx, |workspace, path, cx| {
            let path = dunce::canonicalize(path).unwrap();
            let store = path.join("settings.json");
            let zip = path.join("second-pet.ZIP");
            let before = cx.update(|_, cx| {
                pets::install_test_pet(store.clone(), cx);
                pets::add_test_package(&path, cx);
                let mut settings = pets::settings(cx).clone();
                settings.enabled = false;
                pets::set(settings.clone(), cx);
                let source = &pets::packages(cx)[1];
                gentle_core::pet_archive::export_package(source, &zip).unwrap();
                settings
            });
            open_pets_studio(workspace, cx);
            let saved = std::fs::read(&store).unwrap();
            let position = cx.debug_bounds("settings-page-osdy-pal").unwrap().center();
            cx.simulate_event(FileDropEvent::Entered {
                position,
                paths: ExternalPaths(vec![zip].into()),
            });
            cx.simulate_event(FileDropEvent::Submit { position });
            cx.run_until_parked();

            assert!(cx.debug_bounds("pets-import-success").is_none());
            assert!(
                cx.debug_bounds(t("Unzip the archive, then import the folder."))
                    .is_some()
            );
            assert!(
                cx.debug_bounds("pets-library-selected-second-pet")
                    .is_none()
            );
            cx.update(|_, cx| assert_eq!(pets::settings(cx), &before));
            assert!(!path.join("pets").exists());
            assert_eq!(std::fs::read(store).unwrap(), saved);
        });
    }

    fn assert_pet_inside(
        inner: gpui_kit::Bounds<gpui_kit::Pixels>,
        outer: gpui_kit::Bounds<gpui_kit::Pixels>,
    ) {
        assert!(
            inner.left() >= outer.left()
                && inner.top() >= outer.top()
                && inner.right() <= outer.right()
                && inner.bottom() <= outer.bottom(),
            "sprite {inner:?} overflows {outer:?}"
        );
    }

    fn install_max_size_pet(path: &std::path::Path, cx: &mut gpui_kit::VisualTestContext) {
        use crate::features::pets;
        cx.update(|_, cx| {
            pets::install_test_pet(path.join("settings.json"), cx);
            let mut json = pets::settings(cx).to_json();
            json["size"] = serde_json::json!(150);
            json["position"] = serde_json::json!({"right": 0, "bottom": 0});
            pets::set(gentle_core::pets::Settings::from_json(&json), cx);
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn pets_max_size_overlay_artwork_stays_inside_its_window(cx: &mut TestAppContext) {
        use gpui_kit::{Bounds, point, px, size};
        with_manual_workspace(cx, |_, path, cx| {
            install_max_size_pet(path, cx);
            let viewport = size(px(720.), px(480.));
            cx.simulate_resize(viewport);
            cx.run_until_parked();
            let sprite = cx
                .debug_bounds("pet-overlay-artwork")
                .expect("overlay artwork");
            let container = cx
                .debug_bounds("pet-overlay-viewport")
                .expect("overlay container");
            let hitbox = cx.debug_bounds("pet-overlay").expect("overlay hitbox");
            assert_eq!(sprite, hitbox);
            assert_eq!(sprite.size, size(px(288.), px(312.)));
            assert_pet_inside(sprite, container);
            assert_pet_inside(sprite, Bounds::new(point(px(0.), px(0.)), viewport));
        });
    }

    #[gpui::test]
    fn pets_max_size_stage_artwork_stays_inside_its_well_and_window(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::PetSize;
        use gpui_kit::{Bounds, point, px, size};
        with_manual_workspace(cx, |workspace, path, cx| {
            install_max_size_pet(path, cx);
            open_pets_studio(workspace, cx);
            for viewport in [
                size(px(1200.), px(660.)),
                size(px(900.), px(550.)),
                size(px(720.), px(480.)),
            ] {
                cx.simulate_resize(viewport);
                cx.run_until_parked();
                // The stacked library precedes the preview. Reveal the well
                // before checking containment at every slider step.
                reveal_pets_control(cx, "pets-stage-well");
                let mut previous = px(0.);
                for percent in [55., 75., 100., 150.] {
                    cx.update(|_, cx| {
                        let mut settings = pets::settings(cx).clone();
                        settings.size = PetSize::from_percent(percent);
                        pets::set(settings, cx);
                    });
                    cx.run_until_parked();
                    let sprite = cx
                        .debug_bounds("pets-stage-artwork")
                        .expect("preview artwork");
                    let well = cx.debug_bounds("pets-stage-well").expect("preview well");
                    let width_for_height = sprite.size.height * (192. / 208.);
                    assert!((sprite.size.width - width_for_height).abs() <= px(1.));
                    assert!(
                        sprite.size.width > previous,
                        "preview did not grow at {percent}% for {viewport:?}"
                    );
                    assert_pet_inside(sprite, well);
                    assert_pet_inside(sprite, Bounds::new(point(px(0.), px(0.)), viewport));
                    previous = sprite.size.width;
                }
            }
        });
    }

    #[gpui::test]
    fn pets_size_slider_resizes_preview_and_live_pal_and_saves_on_release(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::themes;
        use gpui_kit::{
            Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px, size,
        };
        use serde_json::json;

        with_manual_workspace(cx, |workspace, path, cx| {
            let store = path.join("settings.json");
            cx.update(|_, cx| {
                pets::install_test_pet(store.clone(), cx);
                pets::set(pets::settings(cx).clone(), cx);
            });
            open_pets_studio(workspace, cx);
            cx.simulate_resize(size(px(1440.), px(1050.)));
            cx.run_until_parked();
            let slider = cx.debug_bounds("pets-size-slider").expect("size slider");
            let start = point(
                slider.origin.x + slider.size.width * (30. / 125.),
                slider.center().y,
            );
            let modifiers = Modifiers::none();
            let on_disk = || themes::read_key(&store, "pets").unwrap()["size"].clone();
            let initial = on_disk();
            let original_preview = cx.debug_bounds("pets-stage-artwork").unwrap().size;
            assert!(cx.debug_bounds("pet-overlay").is_some());
            cx.simulate_event(MouseMoveEvent {
                position: start,
                modifiers,
                pressed_button: None,
            });
            cx.run_until_parked();
            cx.simulate_event(MouseDownEvent {
                position: start,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
                first_mouse: false,
            });
            // Let GPUI recognize the drag while the pointer is still on the control.
            cx.simulate_event(MouseMoveEvent {
                position: slider.center(),
                modifiers,
                pressed_button: Some(MouseButton::Left),
            });
            cx.run_until_parked();
            for (x, label, larger) in [
                (slider.origin.x + px(0.1), "25%", false),
                (slider.origin.x + slider.size.width - px(0.1), "150%", true),
            ] {
                let position = point(x, start.y);
                cx.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    pressed_button: Some(MouseButton::Left),
                });
                cx.run_until_parked();
                assert!(
                    cx.debug_bounds(label).is_some(),
                    "slider did not reach {label}; slider bounds {slider:?}, current 55% label {:?}",
                    cx.debug_bounds("55%"),
                );
                let preview = cx.debug_bounds("pets-stage-artwork").unwrap().size;
                let live = cx.debug_bounds("pet-overlay").unwrap().size;
                if larger {
                    assert!(preview.height > original_preview.height);
                    assert_eq!(live, size(px(288.), px(312.)));
                } else {
                    assert!(preview.height < original_preview.height);
                    assert_eq!(live, size(px(48.), px(52.)));
                }
                assert_eq!(on_disk(), initial);
            }
            cx.simulate_event(MouseUpEvent {
                position: point(slider.origin.x + slider.size.width - px(1.), start.y),
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            });
            cx.run_until_parked();
            assert_eq!(on_disk(), json!(150));
            cx.update(|_, cx| pets::init_test_catalog(store.clone(), cx));
            cx.run_until_parked();
            cx.update(|_, cx| assert_eq!(pets::settings(cx).to_json()["size"], json!(150)));

            for (button, key, percent) in [
                ("pets-size-small", "small", "40%"),
                ("pets-size-medium", "medium", "55%"),
                ("pets-size-large", "large", "75%"),
            ] {
                click_pets(cx, button);
                assert!(cx.debug_bounds(percent).is_some());
                assert_eq!(on_disk(), json!(key));
            }
        });
    }

    #[cfg(any(target_os = "macos", windows))]
    #[gpui::test]
    fn pets_workspace_hides_the_overlay_only_in_desktop_placement(cx: &mut TestAppContext) {
        use crate::features::pets;
        use gentle_core::pets::Settings;

        with_manual_workspace(cx, |workspace, path, cx| {
            cx.update(|_, cx| {
                pets::desktop::init(cx);
                pets::install_test_pet(path.join("settings.json"), cx);
                cx.on_window_closed(|cx, closed| pets::window_closed(closed, cx))
                    .detach();
                workspace.update(cx, |_, cx| cx.notify());
            });
            cx.run_until_parked();
            let original = cx.debug_bounds("pet-overlay").expect("window pet");
            for (place, enabled, expected) in [
                ("desktop", true, None),
                ("window", true, Some(original)),
                ("desktop", true, None),
                ("desktop", false, None),
                ("desktop", true, None),
            ] {
                cx.update(|_, cx| {
                    let mut json = pets::settings(cx).to_json();
                    json["place"] = serde_json::json!(place);
                    json["enabled"] = serde_json::json!(enabled);
                    pets::set(Settings::from_json(&json), cx);
                });
                cx.run_until_parked();
                assert_eq!(
                    cx.debug_bounds("pet-overlay"),
                    expected,
                    "{place}, enabled: {enabled}"
                );
                cx.update(|_, cx| {
                    let windows = cx.windows();
                    let pets = windows
                        .iter()
                        .filter(|window| pets::is_desktop_window(**window, cx))
                        .count();
                    assert_eq!(pets, usize::from(place == "desktop" && enabled));
                });
            }
            cx.update(|window, _| window.remove_window());
            cx.run_until_parked();
        });
        cx.update(|cx| assert!(cx.windows().is_empty()));
    }

    #[gpui::test]
    fn pets_workspace_drag_moves_and_saves_position(cx: &mut TestAppContext) {
        use crate::features::pets;
        use crate::shared::themes;
        use gpui_kit::{
            Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px, size,
        };

        with_manual_workspace(cx, |_, path, cx| {
            let store = path.join("settings.json");
            cx.update(|_, cx| pets::install_test_pet(store.clone(), cx));
            cx.simulate_resize(size(px(960.), px(720.)));
            cx.run_until_parked();
            let start = cx.debug_bounds("pet-overlay").expect("pet on screen");
            let modifiers = Modifiers::none();
            let press = |cx: &mut gpui_kit::VisualTestContext, position| {
                cx.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    pressed_button: None,
                });
                cx.run_until_parked();
                cx.simulate_event(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                });
            };
            let move_to = |cx: &mut gpui_kit::VisualTestContext, position| {
                cx.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    pressed_button: Some(MouseButton::Left),
                });
                cx.run_until_parked();
                cx.debug_bounds("pet-overlay")
            };
            let release = |cx: &mut gpui_kit::VisualTestContext, position| {
                cx.simulate_event(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                });
                cx.run_until_parked();
                let rendered = cx.debug_bounds("pet-overlay");
                let saved = cx.update(|_, cx| pets::settings(cx).position);
                let on_disk = themes::read_key(&store, "pets")
                    .and_then(|value| gentle_core::pets::Settings::from_json(&value).position);
                (rendered, saved, on_disk)
            };

            let from = start.center();
            let delta = point(px(-150.), px(-90.));
            let to = from + delta;
            press(cx, from);
            let dragging = move_to(cx, to);
            let (dropped, saved, on_disk) = release(cx, to);
            let moved = gpui_kit::Bounds::new(start.origin + delta, start.size);
            assert_eq!(
                (dragging, dropped, saved, on_disk),
                (
                    Some(moved),
                    Some(moved),
                    Some((168., 222.)),
                    Some((168., 222.))
                ),
            );

            // A press just below the pet must not pick it up.
            press(cx, point(moved.center().x, moved.bottom() + px(8.)));
            assert_eq!(move_to(cx, from), Some(moved));
            assert_eq!(release(cx, from), (Some(moved), saved, on_disk));

            // Releasing beyond the window keeps the whole pet visible.
            press(cx, moved.center());
            let (clamped, saved, on_disk) = release(cx, point(px(-20.), px(-20.)));
            assert_eq!(clamped.unwrap().origin, point(px(0.), px(0.)));
            assert!(saved.is_some());
            assert_eq!(on_disk, saved);
        });
    }

    #[gpui::test]
    fn manual_editor_previews_captures_and_updates_when_annotated(cx: &mut TestAppContext) {
        use gentle_core::manual::{Capture, Mark, Pairing, Rectangle};
        use gpui_kit::px;
        use image::ImageEncoder as _;

        with_manual_workspace(cx, |workspace, _, cx| {
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&[64; 8], 2, 1, image::ExtendedColorType::Rgba8)
                .unwrap();
            let (browser, first, second) = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                let (first, second) = browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    let first = draft
                        .create_process("First".into(), "Welcome".into())
                        .unwrap();
                    let second = draft
                        .create_process("Second".into(), "Finish".into())
                        .unwrap();
                    draft
                        .append_step_to(
                            first,
                            "g1",
                            "Pending capture".into(),
                            None,
                            Pairing::Pending,
                        )
                        .unwrap();
                    (first, second)
                });
                w.open_manual_editor(pane, window, cx);
                (browser, first, second)
            });
            cx.run_until_parked();
            browser.update(cx, |view, cx| {
                view.manual_draft_mut()
                    .append_step_to(
                        second,
                        "g2",
                        "Captured".into(),
                        Some(Capture {
                            png: png.clone(),
                            dimensions: [2, 1],
                            crop: None,
                            marks: vec![],
                        }),
                        Pairing::Confirmed,
                    )
                    .unwrap();
                cx.notify();
            });
            click_manual(cx, "manual-process-title-1");
            cx.simulate_keystrokes("home");
            cx.simulate_input("Updated ");
            click_manual(cx, "manual-process-description-1");
            cx.simulate_keystrokes("home");
            cx.simulate_input("Updated ");
            browser.update(cx, |view, cx| {
                view.manual_draft_mut()
                    .append_step_to(
                        first,
                        "g3",
                        "Earlier process append".into(),
                        None,
                        Pairing::Pending,
                    )
                    .unwrap();
                cx.notify();
            });
            cx.run_until_parked();
            let mut before = |a, b| {
                let a = cx.debug_bounds(a).expect(a).origin;
                let b = cx.debug_bounds(b).expect(b).origin;
                (a.y, a.x) < (b.y, b.x)
            };
            assert!(before("manual-process-title-1", "manual-process-title-2"));
            assert!(before(
                "manual-step-card-step-g1",
                "manual-step-card-step-g3"
            ));
            click_manual(cx, "manual-image-edit-step-g3");
            click_manual(cx, "manual-editor-notes-step-g3");
            cx.simulate_input("Only the earlier process append");
            cx.run_until_parked();
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                let first = draft.process(first).unwrap();
                let second = draft.process(second).unwrap();
                assert_eq!(
                    (first.title.as_str(), first.description.as_str()),
                    ("Updated First", "Updated Welcome")
                );
                assert_eq!(
                    (second.title.as_str(), second.description.as_str()),
                    ("Second", "Finish")
                );
                assert_eq!(
                    draft
                        .steps()
                        .iter()
                        .map(|step| step.notes.as_str())
                        .collect::<Vec<_>>(),
                    ["", "", "Only the earlier process append"]
                );
            });
            assert!(
                cx.debug_bounds(crate::shared::i18n::t("Pending verification"))
                    .is_none()
            );
            assert!(
                cx.debug_bounds("manual-no-capture-preview-step-g3")
                    .is_some()
            );
            assert!(cx.debug_bounds("manual-step-preview-step-g3").is_none());
            click_manual(cx, "manual-image-done");
            click_manual(cx, "manual-image-edit-step-g2");
            let before = cx
                .debug_bounds("manual-step-preview-step-g2")
                .expect("captured step preview");
            assert!(before.size.width > px(0.) && before.size.width <= px(360.));
            assert_eq!(before.size.height, before.size.width / 2.);

            let crop = Rectangle {
                x: 0.5,
                y: 0.,
                width: 0.5,
                height: 1.,
            };
            let mark = Mark::Arrow {
                from: [0.25, 0.25],
                to: [0.75, 0.75],
            };
            browser.update(cx, |view, cx| {
                assert!(
                    view.manual_draft_mut()
                        .annotate_step("step-g2", Some(crop), vec![mark])
                        .unwrap()
                );
                cx.notify();
            });
            cx.run_until_parked();
            let after = cx
                .debug_bounds("manual-step-preview-step-g2")
                .expect("updated preview");
            assert_eq!(after.size.width, before.size.width);
            assert_eq!(after.size.height, after.size.width);
            browser.read_with(cx, |view, _| {
                let capture = view.manual_draft().steps()[1].capture.as_ref().unwrap();
                assert_eq!(capture.png, png);
                assert_eq!(capture.crop, Some(crop));
                assert_eq!(capture.marks, [mark]);
            });
            click_manual(cx, "manual-image-done");
            drag_manual(cx, "manual-step-card-step-g3", "manual-drop-before-step-g2");
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                let ids = |process| {
                    draft
                        .steps_in_process(process)
                        .map(|step| step.id.as_str())
                        .collect::<Vec<_>>()
                };
                assert_eq!(ids(first), ["step-g1"]);
                assert_eq!(ids(second), ["step-g3", "step-g2"]);
                assert_eq!(draft.last_step_number(), 3);
            });
        });
    }

    #[gpui::test]
    fn manual_editor_hides_verification_and_keeps_pairing_after_reopening(cx: &mut TestAppContext) {
        use crate::shared::i18n::t;
        use gentle_core::manual::{Capture, Pairing};
        use image::ImageEncoder as _;

        with_manual_workspace(cx, |workspace, _, cx| {
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&[64; 16], 4, 1, image::ExtendedColorType::Rgba8)
                .unwrap();
            let capture = || Capture {
                png: png.clone(),
                dimensions: [4, 1],
                crop: None,
                marks: vec![],
            };
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "Needs checking".into(), Some(capture()));
                    draft.append_pending_step("g2", "No capture".into(), None);
                    draft.append_step("g3", "Matched automatically".into(), capture());
                    assert!(draft.confirm_capture("step-g1"));
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            click_manual(cx, "manual-editor-save");
            let shown = |cx: &mut gpui_kit::VisualTestContext, selector| {
                cx.debug_bounds(selector).is_some()
            };
            let assert_hidden = |cx: &mut gpui_kit::VisualTestContext| {
                for selector in [
                    t("Capture verification"),
                    t("Pending verification"),
                    t("Verified automatically"),
                    t("Verified by you"),
                    "manual-confirm-capture-step-g1",
                    "manual-remove-confirmation-step-g1",
                ] {
                    assert!(!shown(cx, selector), "unexpected {selector}");
                }
            };
            assert_hidden(cx);
            click_manual(cx, "manual-image-edit-step-g1");
            assert_hidden(cx);
            click_manual(cx, "manual-image-done");
            first_manual_press(cx, "manual-editor-open", |cx| {
                assert!(!shown(cx, "manual-draft-row-0"));
            });
            assert!(shown(cx, "manual-draft-row-0"));
            let generation = |cx: &gpui_kit::VisualTestContext| {
                browser.read_with(cx, |view, _| view.manual_generation())
            };
            let before = generation(cx);
            let mut on_down = before;
            first_manual_press(cx, "manual-draft-row-0", |cx| on_down = generation(cx));
            assert!(cx.debug_bounds("manual-draft-row-0").is_none());
            assert_eq!(generation(cx), before + 1, "one click loads the draft once");
            assert_eq!(on_down, before, "the draft must not load on mouse-down");
            assert_hidden(cx);
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert!(!draft.is_dirty());
                assert_eq!(draft.steps()[0].capture.as_ref().unwrap().png, png);
                assert_eq!(draft.steps()[0].pairing, Pairing::UserConfirmed);
                assert_eq!(draft.steps()[1].pairing, Pairing::Pending);
                assert_eq!(draft.steps()[2].pairing, Pairing::Confirmed);
            });
        });
    }

    #[gpui::test]
    fn manual_editor_corrects_the_original_and_exports_the_saved_result(cx: &mut TestAppContext) {
        use crate::shared::i18n::t;
        use gentle_core::manual::{Capture, LabelText, Mark, Pairing, Rectangle};
        use gpui_kit::{Modifiers, MouseButton, point, px, size};
        use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

        with_manual_workspace(cx, |workspace, data, cx| {
            let background = Rgba([10, 20, 30, 255]);
            let mut png = std::io::Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(128, 64, background))
                .write_to(&mut png, ImageFormat::Png)
                .unwrap();
            let png = png.into_inner();
            let rect = |x, y, width, height| Rectangle {
                x,
                y,
                width,
                height,
            };
            let original = [
                Mark::Rect(rect(0., 0., 0.25, 0.25)),
                Mark::Arrow {
                    from: [0., 0.5],
                    to: [0.25, 0.5],
                },
            ];
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step(
                        "g1",
                        "Target".into(),
                        Some(Capture {
                            png: png.clone(),
                            dimensions: [128, 64],
                            crop: None,
                            marks: original.to_vec(),
                        }),
                    );
                    draft.append_step(
                        "g2",
                        "Sibling".into(),
                        Capture {
                            png: png.clone(),
                            dimensions: [128, 64],
                            crop: None,
                            marks: vec![],
                        },
                    );
                    draft.append_pending_step("g3", "No image here".into(), None);
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            let position = |cx: &mut gpui_kit::VisualTestContext, [x, y]: [f32; 2]| {
                let bounds = cx.debug_bounds("manual-image-canvas").unwrap();
                assert_eq!(bounds.size.height, bounds.size.width / 2.);
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
            };
            let press = |cx: &mut gpui_kit::VisualTestContext, from| {
                let from = position(cx, from);
                cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
            };
            let release = |cx: &mut gpui_kit::VisualTestContext, to| {
                let to = position(cx, to);
                cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
                cx.run_until_parked();
                cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
                cx.run_until_parked();
            };
            let drag = |cx: &mut gpui_kit::VisualTestContext, from, to| {
                press(cx, from);
                release(cx, to);
            };
            let undo = if cfg!(target_os = "macos") {
                "cmd-z"
            } else {
                "ctrl-z"
            };
            let redo = if cfg!(target_os = "macos") {
                "cmd-shift-z"
            } else {
                "ctrl-shift-z"
            };
            let check = |cx: &gpui_kit::VisualTestContext, pairing, crop, marks: &[Mark], dirty| {
                browser.read_with(cx, |view, _| {
                    let draft = view.manual_draft();
                    let [target, sibling, missing] = draft.steps() else {
                        panic!("expected three steps")
                    };
                    assert_eq!((target.id.as_str(), target.pairing), ("step-g1", pairing));
                    assert_eq!(draft.last_step_number(), 3);
                    assert_eq!(draft.is_dirty(), dirty);
                    let capture = target.capture.as_ref().unwrap();
                    assert_eq!((&capture.png, capture.dimensions), (&png, [128, 64]));
                    assert_eq!(capture.crop, crop);
                    assert_eq!(capture.marks, marks);
                    let sibling_capture = sibling.capture.as_ref().unwrap();
                    assert_eq!(sibling.pairing, Pairing::Confirmed);
                    assert_eq!((&sibling_capture.png, sibling_capture.crop), (&png, None));
                    assert!(sibling_capture.marks.is_empty());
                    assert!(missing.capture.is_none());
                });
            };
            cx.simulate_resize(size(px(900.), px(1080.)));
            click_manual(cx, "manual-image-edit-step-g1");
            assert!(cx.debug_bounds("manual-image-edit-step-g3").is_none());
            assert!(cx.debug_bounds("manual-image-canvas").unwrap().size.width > px(360.));
            click_manual(cx, "manual-image-crop");
            drag(cx, [0.25, 0.25], [0.75, 0.75]);
            let crop = Some(rect(0.25, 0.25, 0.5, 0.5));
            check(cx, Pairing::Pending, crop, &original, true);
            click_manual(cx, "manual-image-clear");
            check(cx, Pairing::Pending, None, &original, true);
            click_manual(cx, "manual-image-done");
            browser.update(cx, |view, cx| {
                assert!(view.manual_draft_mut().confirm_capture("step-g1"));
                cx.notify();
            });
            click_manual(cx, "manual-editor-save");
            click_manual(cx, "manual-image-edit-step-g1");
            let verified = Pairing::UserConfirmed;

            click_manual(cx, "manual-image-crop");
            press(cx, [0.25, 0.25]);
            cx.simulate_keystrokes("escape");
            release(cx, [0.75, 0.75]);
            check(cx, verified, None, &original, false);
            drag(cx, [0.25, 0.25], [0.875, 0.875]);
            drag(cx, [0.875, 0.875], [0.75, 0.75]);
            check(cx, verified, crop, &original, true);

            click_manual(cx, "manual-image-select");
            drag(cx, [0.125, 0.125], [0.5, 0.5]);
            let rectangle = Mark::Rect(rect(0.375, 0.375, 0.25, 0.25));
            let moved = [rectangle, original[1]];
            check(cx, verified, crop, &moved, true);
            drag(cx, [0.625, 0.625], [0.6875, 0.6875]);
            let resized = [Mark::Rect(rect(0.375, 0.375, 0.3125, 0.3125)), original[1]];
            check(cx, verified, crop, &resized, true);
            click_manual(cx, "manual-image-undo");
            check(cx, verified, crop, &moved, true);
            click_manual(cx, "manual-image-redo");
            check(cx, verified, crop, &resized, true);
            cx.simulate_keystrokes(undo);
            check(cx, verified, crop, &moved, true);
            cx.simulate_keystrokes(redo);
            check(cx, verified, crop, &resized, true);
            cx.simulate_keystrokes(undo);

            drag(cx, [0.125, 0.5], [0.125, 0.5]);
            drag(cx, [0.25, 0.5], [0.3125, 0.625]);
            check(
                cx,
                verified,
                crop,
                &[
                    rectangle,
                    Mark::Arrow {
                        from: [0., 0.5],
                        to: [0.3125, 0.625],
                    },
                ],
                true,
            );
            cx.simulate_keystrokes("backspace");
            check(cx, verified, crop, std::slice::from_ref(&rectangle), true);
            click_manual(cx, "manual-image-arrow");
            drag(cx, [0.5, 0.375], [0.5, 0.625]);
            let arrow = Mark::Arrow {
                from: [0.5, 0.375],
                to: [0.5, 0.625],
            };
            click_manual(cx, "manual-image-rectangle");
            drag(cx, [0.75, 0.375], [0.875, 0.625]);
            check(
                cx,
                verified,
                crop,
                &[rectangle, arrow, Mark::Rect(rect(0.75, 0.375, 0.125, 0.25))],
                true,
            );
            cx.simulate_keystrokes("delete");
            check(cx, verified, crop, &[rectangle, arrow], true);

            click_manual(cx, "manual-image-number");
            drag(cx, [0.125, 0.75], [0.125, 0.75]);
            drag(cx, [0.875, 0.75], [0.875, 0.75]);
            click_manual(cx, "manual-image-text");
            drag(cx, [0.875, 0.5], [0.875, 0.5]);
            assert!(cx.debug_bounds("manual-image-label-input").is_some());
            cx.simulate_keystrokes("g o enter");
            cx.run_until_parked();
            let saved = [
                rectangle,
                arrow,
                Mark::Number {
                    at: [0.125, 0.75],
                    number: 1,
                },
                Mark::Number {
                    at: [0.875, 0.75],
                    number: 2,
                },
                Mark::Text {
                    at: [0.875, 0.5],
                    text: LabelText::new("go").unwrap(),
                },
            ];
            check(cx, verified, crop, &saved, true);
            click_manual(cx, "manual-image-done");
            assert!(cx.debug_bounds("manual-image-canvas").is_none());
            click_manual(cx, "manual-editor-save");
            click_manual(cx, "manual-image-edit-step-g1");
            check(cx, verified, crop, &saved, false);
            click_manual(cx, "manual-image-done");
            click_manual(cx, "manual-editor-open");
            click_manual(cx, "manual-draft-row-0");
            assert!(cx.debug_bounds("manual-image-canvas").is_none());
            check(cx, verified, crop, &saved, false);

            click_manual(cx, "manual-editor-export");
            let dest = data.join("edited-export");
            cx.simulate_new_path_selection(|_| Some(dest.clone()));
            cx.run_until_parked();
            let image = image::open(dest.join("images/step-1.png"))
                .unwrap()
                .into_rgba8();
            assert_eq!(image.dimensions(), (64, 32));
            assert_eq!(*image.get_pixel(2, 2), background);
            assert_ne!(*image.get_pixel(16, 10), background); // Rectangle's left edge.
            assert_ne!(*image.get_pixel(32, 16), background); // Arrow's shaft.
            check(cx, verified, crop, &saved, false);

            click_manual(cx, "manual-image-edit-step-g1");
            press(cx, [0.4, 0.4]);
            let reordered = [arrow, rectangle];
            browser.update(cx, |view, cx| {
                assert!(
                    view.manual_draft_mut()
                        .annotate_step("step-g1", crop, reordered.to_vec())
                        .unwrap()
                );
                cx.notify();
            });
            click_manual(cx, "manual-step-save");
            release(cx, [0.5, 0.5]);
            assert!(
                cx.debug_bounds(t("The marks changed. Select a mark again."))
                    .is_some()
            );
            check(cx, verified, crop, &reordered, false);
            click_manual(cx, "manual-image-done");
            click_manual(cx, "manual-editor-close");
            workspace.update_in(cx, |w, window, cx| {
                w.open_manual_editor(w.focused_pane().unwrap(), window, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("manual-image-canvas").is_none());
        });
    }

    fn click_manual(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, gpui_kit::Modifiers::none());
        cx.run_until_parked();
    }

    fn click_focused_manual(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) {
        use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

        let position = cx.debug_bounds(selector).expect(selector).center();
        let modifiers = Modifiers::none();
        cx.simulate_event(MouseMoveEvent {
            position,
            modifiers,
            pressed_button: None,
        });
        cx.run_until_parked();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
        cx.run_until_parked();
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        });
        cx.run_until_parked();
    }

    fn first_manual_press(
        cx: &mut gpui_kit::VisualTestContext,
        selector: &'static str,
        on_press: impl FnOnce(&mut gpui_kit::VisualTestContext),
    ) {
        use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

        cx.deactivate_window();
        cx.run_until_parked();
        let position = cx.debug_bounds(selector).expect(selector).center();
        let modifiers = Modifiers::none();
        cx.simulate_event(MouseMoveEvent {
            position,
            modifiers,
            pressed_button: None,
        });
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: true,
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        on_press(cx);
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        });
        cx.run_until_parked();
    }

    fn drag_manual(
        cx: &mut gpui_kit::VisualTestContext,
        source: &'static str,
        destination: &'static str,
    ) {
        use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

        cx.run_until_parked();
        let from = cx.debug_bounds(source).expect(source).center();
        let to = cx.debug_bounds(destination).expect(destination).center();
        let modifiers = Modifiers::none();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
        cx.simulate_event(MouseMoveEvent {
            position: to,
            modifiers,
            pressed_button: Some(MouseButton::Left),
        });
        cx.run_until_parked();
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers,
            click_count: 1,
        });
        cx.run_until_parked();
    }

    fn drag_onto_manual_card(
        cx: &mut gpui_kit::VisualTestContext,
        source: &'static str,
        destination: &'static str,
        after: bool,
    ) {
        cx.run_until_parked();
        let bounds = cx.debug_bounds(destination).expect(destination);
        let to = gpui_kit::point(
            bounds.origin.x + bounds.size.width * if after { 0.75 } else { 0.25 },
            bounds.origin.y + bounds.size.height * 0.25,
        );
        drag_manual_body_to(cx, source, to);
    }

    fn drag_manual_body_to(
        cx: &mut gpui_kit::VisualTestContext,
        source: &'static str,
        to: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        use gpui_kit::{
            Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point,
        };

        let bounds = cx.debug_bounds(source).expect(source);
        let from = point(
            bounds.center().x,
            bounds.origin.y + bounds.size.height * 0.25,
        );
        let modifiers = Modifiers::none();
        cx.simulate_event(MouseMoveEvent {
            position: from,
            modifiers,
            pressed_button: None,
        });
        cx.run_until_parked();
        cx.simulate_event(MouseDownEvent {
            position: from,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
        for fraction in [0.04, 0.15, 0.4, 0.7, 1.] {
            cx.simulate_event(MouseMoveEvent {
                position: point(
                    from.x + (to.x - from.x) * fraction,
                    from.y + (to.y - from.y) * fraction,
                ),
                modifiers,
                pressed_button: Some(MouseButton::Left),
            });
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("manual-step-drag-preview").is_some());
        cx.simulate_event(MouseUpEvent {
            position: to,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn manual_storyboard_drops_on_card_bodies(cx: &mut TestAppContext) {
        use gentle_core::manual::Pairing;
        use gpui_kit::{px, size};

        with_manual_workspace(cx, |workspace, _, cx| {
            cx.simulate_resize(size(px(1050.), px(1050.)));
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "First".into(), None);
                    draft.append_pending_step("g2", "Second".into(), None);
                    let other = draft.create_process("Other".into(), String::new()).unwrap();
                    draft
                        .append_step_to(other, "g3", "Third".into(), None, Pairing::Pending)
                        .unwrap();
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            let order = |cx: &mut gpui_kit::VisualTestContext, process| {
                browser.read_with(cx, |view, _| {
                    view.manual_draft()
                        .steps_in_process(process)
                        .map(|step| step.id.clone())
                        .collect::<Vec<_>>()
                })
            };
            drag_onto_manual_card(
                cx,
                "manual-step-card-step-g2",
                "manual-step-card-step-g1",
                false,
            );
            let same_process = order(cx, 1);
            drag_onto_manual_card(
                cx,
                "manual-step-card-step-g2",
                "manual-step-card-step-g3",
                true,
            );
            assert_eq!(
                (same_process, order(cx, 1), order(cx, 2)),
                (
                    vec!["step-g2".to_owned(), "step-g1".to_owned()],
                    vec!["step-g1".to_owned()],
                    vec!["step-g3".to_owned(), "step-g2".to_owned()],
                )
            );

            let card = cx.debug_bounds("manual-step-card-step-g1").unwrap();
            let end = cx.debug_bounds("manual-drop-end-1").unwrap();
            let unused = gpui_kit::point(end.origin.x + end.size.width - px(4.), card.center().y);
            assert!(unused.x > card.origin.x + card.size.width);
            drag_manual_body_to(cx, "manual-step-card-step-g2", unused);
            assert_eq!(order(cx, 1), ["step-g1", "step-g2"]);
            assert_eq!(order(cx, 2), ["step-g3"]);
        });
    }

    #[gpui::test]
    fn manual_storyboard_reflows_before_release(cx: &mut TestAppContext) {
        use gpui_kit::{
            Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px, size,
        };

        with_manual_workspace(cx, |workspace, _, cx| {
            cx.simulate_resize(size(px(1050.), px(1050.)));
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "First".into(), None);
                    let other = draft.create_process("Other".into(), String::new()).unwrap();
                    for key in ["g2", "g3"] {
                        draft
                            .append_step_to(
                                other,
                                key,
                                key.into(),
                                None,
                                gentle_core::manual::Pairing::Pending,
                            )
                            .unwrap();
                    }
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            let source = "manual-step-card-step-g1";
            let target = "manual-step-card-step-g2";
            let original = cx.debug_bounds(target).unwrap();
            let start = cx.debug_bounds(source).unwrap();
            let from = point(start.center().x, start.origin.y + start.size.height * 0.25);
            let to = point(original.origin.x + original.size.width * 0.25, from.y);
            let modifiers = Modifiers::none();
            let move_to = |cx: &mut gpui_kit::VisualTestContext, position, pressed_button| {
                cx.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    pressed_button,
                });
                cx.run_until_parked();
            };
            let start_drag = |cx: &mut gpui_kit::VisualTestContext| {
                move_to(cx, from, None);
                cx.simulate_event(MouseDownEvent {
                    position: from,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                });
                move_to(cx, from + point(px(12.), px(0.)), Some(MouseButton::Left));
                move_to(cx, to, Some(MouseButton::Left));
            };
            start_drag(cx);
            let gap = cx
                .debug_bounds("manual-drop-preview")
                .expect("card-sized insertion gap");
            let shifted = cx.debug_bounds(target).unwrap();
            assert_eq!(gap.size, start.size);
            assert_eq!(gap.origin, original.origin);
            assert!(shifted.top() >= gap.bottom() || shifted.left() >= gap.right());
            assert!(cx.debug_bounds(source).is_none());
            browser.read_with(cx, |view, _| {
                assert_eq!(
                    view.manual_draft().steps_in_process(1).next().unwrap().id,
                    "step-g1"
                );
            });
            let after = point(original.origin.x + original.size.width * 0.75, from.y);
            move_to(cx, after, Some(MouseButton::Left));
            let later_gap = cx.debug_bounds("manual-drop-preview").unwrap();
            let restored_target = cx.debug_bounds(target).unwrap();
            let next_card = cx.debug_bounds("manual-step-card-step-g3").unwrap();
            assert!(
                later_gap.top() >= restored_target.bottom()
                    || later_gap.left() >= restored_target.right()
            );
            assert!(next_card.top() >= later_gap.bottom() || next_card.left() >= later_gap.right());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("manual-step-drag-preview").is_none());
            assert!(cx.debug_bounds("manual-drop-preview").is_none());
            assert_eq!(cx.debug_bounds(source), Some(start));
            start_drag(cx);
            move_to(cx, point(px(5.), px(5.)), Some(MouseButton::Left));
            assert!(cx.debug_bounds("manual-drop-preview").is_none());
            assert_eq!(cx.debug_bounds(target), Some(original));
            assert_eq!(cx.debug_bounds(source), Some(start));
            move_to(cx, to, Some(MouseButton::Left));
            assert_eq!(cx.debug_bounds("manual-drop-preview"), Some(gap));
            cx.simulate_event(MouseUpEvent {
                position: to,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("manual-drop-preview").is_none());
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.last_step_number(), 3);
                assert_eq!(draft.steps_in_process(1).count(), 0);
                assert_eq!(
                    draft
                        .steps_in_process(2)
                        .map(|step| step.id.as_str())
                        .collect::<Vec<_>>(),
                    ["step-g1", "step-g2", "step-g3"]
                );
            });
        });
    }

    #[gpui::test]
    fn manual_storyboard_drag_previews_and_reorders_into_an_empty_process(cx: &mut TestAppContext) {
        use gpui_kit::{
            Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, px, size,
        };

        with_manual_workspace(cx, |workspace, _, cx| {
            cx.simulate_resize(size(px(1050.), px(1050.)));
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "First".into(), None);
                    draft.append_pending_step("g2", "Second".into(), None);
                    draft.create_process("Empty".into(), String::new()).unwrap();
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            drag_manual(cx, "manual-step-card-step-g2", "manual-drop-before-step-g1");
            browser.read_with(cx, |view, _| {
                assert_eq!(view.manual_draft().steps()[0].id, "step-g2")
            });

            let from = cx
                .debug_bounds("manual-step-card-step-g2")
                .unwrap()
                .center();
            let to = cx.debug_bounds("manual-drop-end-2").unwrap().center();
            let modifiers = Modifiers::none();
            cx.simulate_event(MouseDownEvent {
                position: from,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
                first_mouse: false,
            });
            cx.simulate_event(MouseMoveEvent {
                position: to,
                modifiers,
                pressed_button: Some(MouseButton::Left),
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("manual-step-drag-preview").is_some());
            assert!(cx.debug_bounds("manual-drop-preview").is_some());
            assert!(cx.debug_bounds("manual-step-card-step-g2").is_none());
            cx.simulate_event(MouseUpEvent {
                position: to,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("manual-step-drag-preview").is_none());
            assert!(cx.debug_bounds("manual-dimmed-card-step-g2").is_none());
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.steps_in_process(1).next().unwrap().id, "step-g1");
                assert_eq!(draft.steps_in_process(2).next().unwrap().id, "step-g2");
                assert_eq!(draft.last_step_number(), 2);
            });
        });
    }

    #[gpui::test]
    fn manual_storyboard_has_a_fixed_two_line_instruction_preview(cx: &mut TestAppContext) {
        with_manual_workspace(cx, |workspace, _, cx| {
            let multiline =
                "First line\nSecond line\nA third line that should not enlarge the card";
            workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                w.browser_view(pane).unwrap().update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "Short".into(), None);
                    draft.append_pending_step("g2", multiline.into(), None);
                });
                w.open_manual_editor(pane, window, cx);
            });
            let mut bounds = |selector| cx.debug_bounds(selector).expect(selector);
            let short = bounds("Short");
            let long = bounds(multiline);
            assert_eq!(long.size.height, short.size.height * 2.);
            assert_eq!(
                bounds("manual-step-card-step-g1").size,
                bounds("manual-step-card-step-g2").size,
            );
        });
    }

    #[gpui::test]
    fn manual_overlay_asks_before_deleting_a_step(cx: &mut TestAppContext) {
        use gentle_core::manual::Capture;
        use gpui_kit::{component::WindowExt as _, px, size};
        use image::ImageEncoder as _;

        with_manual_workspace(cx, |workspace, _, cx| {
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&[64; 8], 2, 1, image::ExtendedColorType::Rgba8)
                .unwrap();
            cx.simulate_resize(size(px(1050.), px(1050.)));
            let browser = workspace.update_in(cx, |w, window, cx| {
                window.activate_window();
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.append_pending_step("g1", "Keep me".into(), None);
                    draft.append_pending_step(
                        "g2",
                        "Delete me".into(),
                        Some(Capture {
                            png,
                            dimensions: [2, 1],
                            marks: vec![],
                            crop: None,
                        }),
                    );
                    draft.mark_saved("saved".into());
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            assert!(cx.debug_bounds("manual-delete-step-step-g2").is_none());
            drag_manual(cx, "manual-step-card-step-g2", "manual-drop-before-step-g1");
            browser.update(cx, |view, cx| {
                let draft = view.manual_draft_mut();
                assert_eq!(draft.steps()[0].instruction, "Delete me");
                assert!(draft.is_dirty());
                draft.mark_saved("saved".into());
                cx.notify();
            });

            let unchanged = |cx: &gpui_kit::VisualTestContext| {
                browser.read_with(cx, |view, _| {
                    let draft = view.manual_draft();
                    assert_eq!(
                        draft.steps().len(),
                        2,
                        "Delete step removed the step before confirmation"
                    );
                    assert_eq!(draft.steps()[0].instruction, "Delete me");
                    assert_eq!(draft.steps()[1].instruction, "Keep me");
                    assert_eq!(draft.last_step_number(), 2);
                    assert!(!draft.is_dirty());
                });
            };
            click_manual(cx, "manual-image-edit-step-g2");
            let delete = "manual-delete-step-step-g2";
            let screen_focus = cx.update(|window, cx| window.focused(cx));
            click_focused_manual(cx, "manual-editor-notes-step-g2");
            cx.update(|window, cx| {
                assert!(window.is_window_active());
                let focused = window.focused(cx);
                assert!(focused.is_some());
                assert_ne!(focused, screen_focus, "Notes should hold keyboard focus");
            });
            click_focused_manual(cx, delete);
            cx.update(|window, cx| {
                assert!(
                    window.has_active_dialog(cx),
                    "one focused click must open confirmation"
                );
            });
            unchanged(cx);
            click_focused_manual(cx, "manual-delete-step-cancel");
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            unchanged(cx);

            let mut open_on_down = false;
            first_manual_press(cx, delete, |cx| {
                open_on_down = cx.update(|window, cx| window.has_active_dialog(cx));
                unchanged(cx);
            });
            unchanged(cx);
            cx.update(|window, cx| {
                assert!(
                    window.has_active_dialog(cx),
                    "the confirmation must be open after the first click's mouse-up"
                );
            });
            assert!(!open_on_down, "confirmation must not open on mouse-down");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            unchanged(cx);

            click_manual(cx, delete);
            click_manual(cx, "manual-delete-step-confirm");
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            assert!(cx.debug_bounds("Delete me").is_none());
            assert!(cx.debug_bounds("Keep me").is_some());
            assert!(cx.debug_bounds("manual-step-card-step-g2").is_none());
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.steps().len(), 1);
                assert_eq!(draft.steps()[0].instruction, "Keep me");
                assert_eq!(draft.last_step_number(), 2);
                assert!(draft.is_dirty());
            });
        });
    }

    #[gpui::test]
    fn manual_dirty_tab_close_preserves_or_drops_the_draft_as_chosen(cx: &mut TestAppContext) {
        use crate::features::workspace::{ClosePane, CloseTab};
        use gpui_kit::component::WindowExt as _;

        with_manual_workspace(cx, |workspace, data, cx| {
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                w.browser_view(w.focused_pane().unwrap()).unwrap()
            });
            let open = |cx: &mut gpui_kit::VisualTestContext| {
                workspace.read_with(cx, |w, _| !w.space().tabs.is_empty())
            };
            let asking = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| window.has_active_dialog(cx))
            };
            let drafts = data.join("manual-drafts");
            let dirty = |cx: &gpui_kit::VisualTestContext| {
                browser.read_with(cx, |view, _| {
                    assert_eq!(view.manual_draft().steps()[0].instruction, "Keep my work");
                    assert!(view.manual_draft().is_dirty());
                    assert!(view.manual_draft().saved_id().is_none());
                });
            };
            browser.update(cx, |view, _| {
                view.append_pending_capture(None, "Keep my work".into(), None, "grant", 1);
            });

            workspace.update_in(cx, |w, window, cx| w.on_close_pane(&ClosePane, window, cx));
            assert!(
                asking(cx),
                "Close Pane must ask before closing a dirty browser tab"
            );
            click_manual(cx, "manual-unsaved-cancel");
            assert!(!asking(cx));
            assert!(open(cx));
            dirty(cx);
            assert!(!drafts.exists());

            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(
                    serde_json::json!({"op": "close", "tab": format!("tab-{}", w.focused_pane().unwrap())}),
                    reply, window, cx,
                );
            });
            assert!(asking(cx));
            assert_eq!(
                answer.try_recv().unwrap(),
                gentle_core::browser::error(
                    "confirmation_required",
                    "The manual draft has unsaved changes.",
                )
            );
            cx.simulate_keystrokes("escape");
            assert!(!asking(cx));
            assert!(open(cx));
            dirty(cx);
            assert!(!drafts.exists());

            std::fs::write(&drafts, "not a directory").unwrap();
            workspace.update_in(cx, |w, window, cx| w.on_close_tab(&CloseTab, window, cx));
            assert!(asking(cx));
            click_manual(cx, "manual-unsaved-save");
            assert!(open(cx));
            dirty(cx);
            assert_eq!(std::fs::read_to_string(&drafts).unwrap(), "not a directory");
            assert!(cx.debug_bounds("manual-unsaved-save-error").is_some());
            cx.simulate_keystrokes("escape");
            assert!(!asking(cx));

            workspace.update_in(cx, |w, window, cx| {
                w.close_tab_by_id(w.tab().unwrap().id, window, cx);
            });
            assert!(asking(cx));
            click_manual(cx, "manual-unsaved-discard");
            assert!(!asking(cx));
            assert!(!open(cx));
            assert_eq!(std::fs::read_to_string(&drafts).unwrap(), "not a directory");
            workspace.update_in(cx, |w, window, cx| w.reopen_closed(window, cx));
            workspace.update_in(cx, |w, window, cx| {
                let browser = w.browser_view(w.focused_pane().unwrap()).unwrap();
                assert!(browser.read(cx).manual_draft().steps().is_empty());
                w.close_tab(0, window, cx);
            });
            assert!(!asking(cx));
            assert!(!open(cx));

            std::fs::remove_file(&drafts).unwrap();
            workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let browser = w.browser_view(w.focused_pane().unwrap()).unwrap();
                browser.update(cx, |view, _| {
                    view.append_pending_capture(None, "Save my work".into(), None, "grant", 1);
                });
                w.close_tab(0, window, cx);
            });
            assert!(asking(cx));
            click_manual(cx, "manual-unsaved-save");
            assert!(!asking(cx));
            assert!(!open(cx));
            let entries: Vec<_> = std::fs::read_dir(drafts)
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(entries.len(), 1);
            let saved: serde_json::Value = serde_json::from_slice(
                &std::fs::read(entries[0].path().join("draft.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(saved["steps"][0]["instruction"], "Save my work");
        });
    }

    #[gpui::test]
    fn manual_non_browser_tab_closes_without_a_dialog(cx: &mut TestAppContext) {
        use crate::features::workspace::{PaneFactories, PaneItem, PaneKind};
        use gpui_kit::component::WindowExt as _;

        with_manual_workspace(cx, |workspace, data, cx| {
            cx.update(|_, cx| {
                cx.set_global(PaneFactories {
                    file: Some(std::rc::Rc::new(|_, _, cx| PaneItem {
                        kind: PaneKind::File,
                        view: cx.new(|_| Invisible).into(),
                        focus: cx.focus_handle(),
                        title: std::rc::Rc::new(|_| "Preview".into()),
                        unsaved: None,
                    })),
                    ..PaneFactories::get(cx)
                });
            });
            workspace.update_in(cx, |w, window, cx| {
                w.open_file(data.join("preview.txt"), window, cx);
                assert_eq!(w.space().tabs.len(), 1);
                w.close_tab(0, window, cx);
                assert!(w.space().tabs.is_empty());
            });
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            assert!(!data.join("manual-drafts").exists());
        });
    }

    #[gpui::test]
    fn manual_package_footer_exports_live_edits_and_imports_only_after_confirmation(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;

        with_manual_workspace(cx, |workspace, data, cx| {
            let browser = workspace.update_in(cx, |w, window, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                browser.update(cx, |view, _| {
                    let draft = view.manual_draft_mut();
                    draft.edit_title("Setup: new".into());
                    draft.append_pending_step("g1", "Click Next".into(), None);
                });
                w.open_manual_editor(pane, window, cx);
                browser
            });
            let archive = data.join("export.zip");
            click_manual(cx, "manual-editor-export-draft");
            cx.simulate_new_path_selection(|_| Some(archive.clone()));
            cx.run_until_parked();
            assert!(archive.is_file());
            let root = data.join("manual-drafts");
            assert!(!root.exists());
            browser.update(cx, |view, cx| {
                let draft = view.manual_draft_mut();
                assert!(draft.is_dirty());
                assert!(draft.saved_id().is_none());
                draft.edit_title("Keep me".into());
                cx.notify();
            });
            let invalid = data.join("invalid.zip");
            std::fs::write(&invalid, b"not a ZIP").unwrap();
            let select = |cx: &mut gpui_kit::VisualTestContext, path: &std::path::Path| {
                click_manual(cx, "manual-editor-import-draft");
                assert!(cx.did_prompt_for_paths());
                cx.simulate_path_prompt_response(|options| {
                    assert!(options.files && !options.directories && !options.multiple);
                    Some(vec![path.to_owned()])
                });
                cx.run_until_parked();
            };
            select(cx, &invalid);
            assert!(
                cx.debug_bounds("Choose a valid manual draft ZIP within the size limits.")
                    .is_some()
            );
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            assert!(!root.exists());
            select(cx, &archive);
            cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
            click_manual(cx, "manual-unsaved-cancel");
            assert!(!root.exists());
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert!(draft.is_dirty());
                assert_eq!(draft.title(), "Keep me");
                assert_eq!(draft.last_step_number(), 1);
            });
            select(cx, &archive);
            click_manual(cx, "manual-unsaved-save");
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            let saved: Vec<_> = std::fs::read_dir(&root)
                .unwrap()
                .map(|entry| {
                    let path = entry.unwrap().path();
                    let json: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(path.join("draft.json")).unwrap())
                            .unwrap();
                    json["title"].as_str().unwrap().to_owned()
                })
                .collect();
            assert_eq!(saved.len(), 2);
            assert!(saved.iter().any(|title| title == "Keep me"));
            let id = browser.update(cx, |view, cx| {
                let draft = view.manual_draft_mut();
                assert_eq!(draft.title(), "Setup: new");
                assert_eq!(draft.steps()[0].instruction, "Click Next");
                assert!(!draft.is_dirty());
                let id = draft.saved_id().unwrap().to_owned();
                draft.edit_title("Discard me".into());
                cx.notify();
                id
            });
            select(cx, &archive);
            click_manual(cx, "manual-unsaved-discard");
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.title(), "Setup: new");
                assert_ne!(draft.saved_id(), Some(id.as_str()));
                assert!(!draft.is_dirty());
            });
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
            let old: serde_json::Value =
                serde_json::from_slice(&std::fs::read(root.join(id).join("draft.json")).unwrap())
                    .unwrap();
            assert_eq!(old["title"], "Setup: new");
        });
    }

    #[gpui::test]
    fn manual_open_over_dirty_draft_uses_the_same_three_choices(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        with_manual_workspace(cx, |workspace, data, cx| {
            let edit = |title: &str, cx: &mut gpui_kit::VisualTestContext| {
                let browser = workspace.update_in(cx, |w, window, cx| {
                    w.open_browser_tab(window, cx);
                    let pane = w.focused_pane().unwrap();
                    w.open_manual_editor(pane, window, cx);
                    w.browser_view(pane).unwrap()
                });
                click_manual(cx, "manual-editor-title");
                cx.simulate_input(title);
                cx.run_until_parked();
                browser
            };
            edit("Saved target", cx);
            click_manual(cx, "manual-editor-save");
            let count = || {
                std::fs::read_dir(data.join("manual-drafts"))
                    .unwrap()
                    .count()
            };
            assert_eq!(count(), 1);
            for (choice, title, is_dirty, saved) in [
                ("escape", "Current edits", true, 1),
                ("manual-unsaved-discard", "Saved target", false, 1),
                ("manual-unsaved-save", "Saved target", false, 2),
            ] {
                let browser = edit("Current edits", cx);
                click_manual(cx, "manual-editor-open");
                click_manual(cx, "manual-draft-row-0");
                cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
                if choice == "escape" {
                    cx.simulate_keystrokes(choice);
                    cx.run_until_parked();
                } else {
                    click_manual(cx, choice);
                }
                cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
                browser.read_with(cx, |view, _| {
                    assert_eq!(view.manual_draft().title(), title);
                    assert_eq!(view.manual_draft().is_dirty(), is_dirty);
                });
                assert_eq!(count(), saved);
                assert_eq!(cx.debug_bounds("manual-draft-row-0").is_some(), is_dirty);
                click_manual(cx, "manual-editor-close");
            }
        });
    }

    #[gpui::test]
    fn devices_overlay_keeps_the_workspace_browser_surface_and_page(cx: &mut TestAppContext) {
        use gentle_core::workspaces::layout::DockOverlay;
        use gpui_kit::{Bounds, point, px, size};

        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            crate::features::devices::hub(cx).update(cx, |hub, cx| {
                let mut prefs = hub.prefs();
                prefs.enabled = false;
                hub.set_prefs(prefs, cx);
            });
            workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let pane = w.focused_pane().unwrap();
                let browser = w.browser_view(pane).unwrap();
                let panel = browser.read(cx).panel().clone();
                let surface = panel.read(cx).surface().clone();
                panel.update(cx, |panel, cx| panel.navigate(CANVAS.into(), None, cx));
                let before = browser.read(cx).snapshot(cx);
                w.devices.update(cx, |panel, cx| panel.show(cx));
                let layout = w.sidebar_layout(900., 1., 0., cx);
                assert_eq!(layout.overlay, Some(DockOverlay::Devices));
                assert_eq!(layout.chat_width, 900. - layout.outer_gaps);
                let surfaces = w.sync_web_views(false, true, true, window, cx);
                assert_eq!(surfaces.as_slice(), std::slice::from_ref(&surface));
                let overlay = Bounds::new(point(px(490.), px(36.)), size(px(400.), px(658.)));
                surface.update(cx, |surface, cx| {
                    surface.set_dock_overlay(Some(overlay), window, cx);
                });

                let layout = w.sidebar_layout(1400., 1., 0., cx);
                assert_eq!(layout.overlay, None);
                assert!(w.sync_web_views(false, false, false, window, cx).is_empty());
                assert_eq!(w.focused_pane(), Some(pane));
                assert_eq!(w.browser_view(pane), Some(browser.clone()));
                assert_eq!(panel.read(cx).surface(), &surface);
                assert_eq!(browser.read(cx).snapshot(cx), before);
            });
        });
    }

    #[gpui::test]
    fn browser_tab_rejects_tiling_and_splitting_without_changing_layout(cx: &mut TestAppContext) {
        use crate::features::workspace::{NewAgentPane, SplitRight, TilePane};
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| w.open_browser_tab(window, cx));
            let layout = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            let before = layout(cx);
            assert_eq!(before.len(), 1);
            workspace.update(cx, |w, cx| w.on_tile_pane(&TilePane, window, cx));
            assert_eq!(layout(cx), before);
            workspace.update(cx, |w, cx| w.on_split_right(&SplitRight, window, cx));
            assert_eq!(layout(cx), before);
            workspace.update(cx, |w, cx| w.on_new_agent_pane(&NewAgentPane, window, cx));
            assert_eq!(layout(cx), before);
        });
    }

    #[gpui::test]
    fn browser_tab_is_listed_and_addressable_by_pane_id(cx: &mut TestAppContext) {
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| w.open_browser_tab(window, cx));
            let name = format!("tab-{}", workspace.read(cx).focused_pane().unwrap());
            let mut request = |op, cx: &mut App| {
                let (reply, answer) = std::sync::mpsc::channel();
                workspace.update(cx, |w, cx| w.browser_request(op, reply, window, cx));
                answer.try_recv().expect("request answers synchronously")
            };
            assert_eq!(
                request(json!({"op": "tabs"}), cx),
                json!({"ok": {"tabs": [{
                    "tab": name, "url": "about:blank", "title": "about:blank",
                    "shown": true, "driven": false, "profile": "shared"
                }]}})
            );
            assert_eq!(
                request(json!({"op": "release", "tab": name}), cx),
                json!({"ok": {"released": name}})
            );
            assert_eq!(
                request(json!({"op": "close", "tab": name}), cx),
                json!({"ok": {"closed": name}})
            );
            assert_eq!(
                request(json!({"op": "tabs"}), cx),
                json!({"ok": {"tabs": []}})
            );
        });
    }

    #[gpui::test]
    fn browser_tab_sends_previews_to_their_own_tab(cx: &mut TestAppContext) {
        use crate::features::workspace::{PaneFactories, PaneItem, PaneKind};
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            // The workspace chooses placement; no real file viewer is needed.
            let factories = PaneFactories {
                file: Some(std::rc::Rc::new(|_, _, cx| PaneItem {
                    kind: PaneKind::File,
                    view: cx.new(|_| Invisible).into(),
                    focus: cx.focus_handle(),
                    title: std::rc::Rc::new(|_| "Preview".into()),
                    unsaved: None,
                })),
                ..PaneFactories::get(cx)
            };
            cx.set_global(factories);
            workspace.update(cx, |w, cx| w.open_browser_tab(window, cx));
            let layout = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            let browser = layout(cx)[0].clone();
            for name in ["first.txt", "second.txt"] {
                let path = std::env::temp_dir().join(name);
                workspace.update(cx, |w, cx| w.open_file(path.clone(), window, cx));
                let tabs = layout(cx);
                assert_eq!(tabs.len(), 2);
                assert_eq!(tabs[0], browser);
                let panes = tabs[1].layout.leaves();
                assert_eq!(panes.len(), 1);
                assert_eq!(panes[0].path.as_ref(), Some(&path));
            }
            let before = layout(cx);
            workspace.update(cx, |w, cx| w.split_with_kind(PaneKind::Browser, window, cx));
            assert_eq!(layout(cx), before);
        });
    }

    #[gpui::test]
    fn browser_tab_rejects_center_and_edge_drops(cx: &mut TestAppContext) {
        use crate::features::workspace::DropZone;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let (first, second) = workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let first = w.focused_pane().unwrap();
                w.open_browser_tab(window, cx);
                (first, w.focused_pane().unwrap())
            });
            let layout = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            let before = layout(cx);
            for zone in [DropZone::Center, DropZone::at(0.95, 0.50)] {
                workspace.update(cx, |w, cx| w.move_pane(first, second, zone, window, cx));
                assert_eq!(layout(cx), before);
                assert_eq!(workspace.read(cx).focused_pane(), Some(second));
            }
        });
    }

    #[gpui::test]
    fn dropping_a_tab_on_a_pane_duplicates_its_pane_at_the_zone(cx: &mut TestAppContext) {
        use crate::features::workspace::{DropZone, PaneFactories, PaneItem, PaneKind, SplitAxis};
        use crate::shared::pane::PaneTree;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let factories = PaneFactories {
                file: Some(std::rc::Rc::new(|_, _, cx| PaneItem {
                    kind: PaneKind::File,
                    view: cx.new(|_| Invisible).into(),
                    focus: cx.focus_handle(),
                    title: std::rc::Rc::new(|_| "File".into()),
                    unsaved: None,
                })),
                ..PaneFactories::get(cx)
            };
            cx.set_global(factories);
            let dir = std::env::temp_dir().join(format!("drag-to-pane-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
            std::fs::write(&a, "a").unwrap();
            std::fs::write(&b, "b").unwrap();
            let (source, target) = workspace.update(cx, |w, cx| {
                w.open_file_in_tab(a.clone(), window, cx);
                let source = w.space().tabs[w.space().active].id;
                w.open_file_in_tab(b.clone(), window, cx);
                (source, w.focused_pane().unwrap())
            });
            let tabs = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            let paths = |layout: &PaneTree<crate::features::workspaces::SavedPane>| {
                layout
                    .leaves()
                    .into_iter()
                    .map(|pane| pane.path.clone().unwrap())
                    .collect::<Vec<_>>()
            };
            // An edge: the duplicate goes on that side; the source tab stays.
            workspace.update(cx, |w, cx| {
                w.drop_tab(source, target, DropZone::Left, window, cx)
            });
            let saved = tabs(cx);
            assert_eq!(saved.len(), 2);
            assert_eq!(paths(&saved[0].layout), vec![a.clone()]);
            assert_eq!(paths(&saved[1].layout), vec![a.clone(), b.clone()]);
            assert!(matches!(
                saved[1].layout,
                PaneTree::Split {
                    axis: SplitAxis::Horizontal,
                    ..
                }
            ));
            // The middle splits to the right of the target.
            workspace.update(cx, |w, cx| {
                w.drop_tab(source, target, DropZone::Center, window, cx)
            });
            let saved = tabs(cx);
            assert_eq!(saved.len(), 2);
            assert_eq!(
                paths(&saved[1].layout),
                vec![a.clone(), b.clone(), a.clone()]
            );
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    struct MirrorFixture(std::path::PathBuf);

    impl MirrorFixture {
        fn new() -> Self {
            let nonce = getrandom::u64().unwrap();
            let dir = std::env::temp_dir()
                .join(format!("gs-agent-mirror-{}-{nonce}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("session.jsonl"), b"").unwrap();
            Self(dir)
        }

        fn saved_agent(&self) -> super::super::SavedPane {
            super::super::SavedPane {
                kind: super::super::PaneKind::Agent,
                // Even if a restored tab is activated, its missing cwd prevents spawning.
                cwd: self.0.join("missing"),
                session: Some(self.0.join("session.jsonl")),
                path: None,
                browser: None,
            }
        }

        fn history_session(&self, id: &str) -> (std::path::PathBuf, std::path::PathBuf) {
            let file = self.0.join(format!("{id}.jsonl"));
            let cwd = self.saved_agent().cwd;
            Self::write_session(&file, &cwd, id);
            (file, cwd)
        }

        fn write_session(file: &std::path::Path, cwd: &std::path::Path, id: &str) {
            let header = serde_json::json!({"type": "session", "version": 3, "id": id, "cwd": cwd});
            std::fs::write(file, format!("{header}\n")).unwrap();
        }

        /// Only the other project's filename advertises the id.
        fn shell_session_with_duplicate_id(
            &self,
            id: &str,
        ) -> (std::path::PathBuf, std::path::PathBuf) {
            use gentle_core::sessions::session_dir_name;

            let cwd = self.saved_agent().cwd;
            let other = self.0.join("other-project");
            let dir = |cwd: &std::path::Path| {
                let dir = self.0.join("sessions").join(session_dir_name(cwd));
                std::fs::create_dir_all(&dir).unwrap();
                dir
            };
            let local = dir(&cwd).join("renamed.jsonl");
            Self::write_session(&local, &cwd, id);
            let foreign = dir(&other).join(format!("2024-01-01T00-00-00-000Z_{id}.jsonl"));
            Self::write_session(&foreign, &other, id);
            (local, cwd)
        }
    }

    impl Drop for MirrorFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(in crate::features::workspace) fn mirror_test_agent(
        w: &mut Workspace,
        resume: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Workspace>,
    ) -> super::super::PaneId {
        let pane = w.new_agent_pane(w.space().root.clone(), None, resume, false, window, cx);
        w.panes[&pane]
            .session
            .as_ref()
            .unwrap()
            .update(cx, |session, _| {
                session.suppress_backend_start();
            });
        w.push_pane_tab(pane, window, cx);
        pane
    }

    fn mirror_test_saved_tab(
        w: &mut Workspace,
        layout: super::super::PaneTree<super::super::SavedPane>,
    ) -> usize {
        use super::super::{SavedTab, Tab, TabState};
        let id = w.alloc_id();
        w.space_mut().tabs.push(Tab {
            id,
            pinned: false,
            state: TabState::Unbuilt(SavedTab {
                layout,
                focused: 0,
                pinned: false,
            }),
        });
        id
    }

    #[derive(Clone, Copy)]
    enum SessionOverlayOpen {
        OtherCwd,
        SameCwd,
        Alias,
        NotOpen,
        ShellId,
        ShellConfirm,
        ShellCustomCwd,
        #[cfg(unix)]
        Floating,
    }

    #[gpui::test]
    fn session_overlay_open_reveals_the_live_pane_from_another_cwd(cx: &mut TestAppContext) {
        check_session_overlay_open(cx, SessionOverlayOpen::OtherCwd);
    }

    #[gpui::test]
    fn session_overlay_open_does_not_switch_an_unrelated_agent_in_the_same_cwd(
        cx: &mut TestAppContext,
    ) {
        check_session_overlay_open(cx, SessionOverlayOpen::SameCwd);
    }

    #[gpui::test]
    fn session_overlay_open_recognizes_a_canonical_path_alias(cx: &mut TestAppContext) {
        check_session_overlay_open(cx, SessionOverlayOpen::Alias);
    }

    #[gpui::test]
    fn session_overlay_open_still_opens_a_session_not_held_by_a_live_pane(cx: &mut TestAppContext) {
        check_session_overlay_open(cx, SessionOverlayOpen::NotOpen);
    }

    #[gpui::test]
    fn session_overlay_open_resolves_a_shell_id_and_reveals_the_live_pane(cx: &mut TestAppContext) {
        check_session_overlay_open(cx, SessionOverlayOpen::ShellId);
    }

    #[gpui::test]
    fn session_overlay_open_reveals_the_holder_with_a_custom_session_cwd_alias(
        cx: &mut TestAppContext,
    ) {
        check_session_overlay_open(cx, SessionOverlayOpen::ShellCustomCwd);
    }

    #[gpui::test]
    fn session_overlay_open_resolves_the_shell_id_again_after_confirmation(
        cx: &mut TestAppContext,
    ) {
        check_session_overlay_open(cx, SessionOverlayOpen::ShellConfirm);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn session_overlay_open_reveals_the_floating_agents_host(cx: &mut TestAppContext) {
        check_session_overlay_open(cx, SessionOverlayOpen::Floating);
    }

    fn check_session_overlay_open(cx: &mut TestAppContext, case: SessionOverlayOpen) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::{Modifiers, VisualTestContext};
        use pi_rpc::desktop_rpc::SessionEntry;
        use std::{cell::RefCell, rc::Rc};

        use super::super::PaneTree;
        use crate::features::sessions::{SessionsEvent, SessionsView};

        let fixture = MirrorFixture::new();
        let shell = matches!(
            case,
            SessionOverlayOpen::ShellId
                | SessionOverlayOpen::ShellConfirm
                | SessionOverlayOpen::ShellCustomCwd
        );
        let (file, cwd) = match case {
            SessionOverlayOpen::ShellCustomCwd => {
                let cwd = fixture.saved_agent().cwd;
                let flat = fixture.0.join("flat");
                std::fs::create_dir_all(cwd.join("sub")).unwrap();
                std::fs::create_dir(&flat).unwrap();
                std::fs::write(
                    fixture.0.join("settings.json"),
                    serde_json::json!({"sessionDir": &flat}).to_string(),
                )
                .unwrap();
                let file = flat.join("open.jsonl");
                MirrorFixture::write_session(&file, &cwd.join("sub").join(".."), "open");
                (file, cwd)
            }
            _ if shell => fixture.shell_session_with_duplicate_id("open"),
            _ => fixture.history_session("open"),
        };
        let after_confirmation = matches!(case, SessionOverlayOpen::ShellConfirm)
            .then(|| file.with_file_name("2024-01-01T00-00-00-000Z_open.jsonl"));
        let preflights = Rc::new(RefCell::new(Vec::new()));
        let (other_file, _) = fixture.history_session("other");
        let path = if matches!(case, SessionOverlayOpen::Alias) {
            std::fs::create_dir(fixture.0.join("sub")).unwrap();
            fixture
                .0
                .join("sub")
                .join("..")
                .join(file.file_name().unwrap())
        } else {
            file.clone()
        };
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            window.replace_root(cx, |window, cx| {
                gpui_kit::base::Root::new(workspace.clone(), window, cx)
            });
            let before = workspace.update(cx, |w, cx| {
                w.space_mut().root = cwd.clone();
                let live = match case {
                    SessionOverlayOpen::NotOpen => None,
                    #[cfg(unix)]
                    SessionOverlayOpen::Floating => {
                        let floating = w.remote_test_floating_agent(0, window, cx);
                        floating.update(cx, |s, cx| s.resume_when_ready(file.clone(), cx));
                        Some(w.space().tabs.last().unwrap().leaves()[0])
                    }
                    _ => {
                        let held = after_confirmation.as_ref().unwrap_or(&file);
                        Some(mirror_test_agent(w, Some(held.clone()), window, cx))
                    }
                };
                let same_cwd = shell || matches!(case, SessionOverlayOpen::SameCwd);
                if !same_cwd {
                    w.space_mut().root = fixture.0.join("unrelated-cwd");
                }
                mirror_test_agent(w, Some(other_file.clone()), window, cx);
                assert_eq!(w.active_cwd(cx).as_ref() == Some(&cwd), same_cwd);
                let other = w.active_session().unwrap();
                let conversation = other.read(cx).conversation();

                // An unbuilt tab naming the same file is not a live owner.
                let mut saved = fixture.saved_agent();
                saved.session = Some(file.clone());
                mirror_test_saved_tab(w, PaneTree::Leaf(saved));
                let view = cx.new(|cx| {
                    if shell {
                        SessionsView::with_shell_rows_for_test(
                            fixture.0.clone(),
                            cwd.clone(),
                            vec![SessionEntry {
                                id: "open".into(),
                                name: None,
                                modified: 0,
                                message_count: None,
                                first_message: String::new(),
                                project: gentle_core::sessions::project_name(&cwd),
                                current: false,
                            }],
                            Some(other.clone()),
                            window,
                            cx,
                        )
                    } else {
                        SessionsView::with_file_for_test(
                            &path,
                            Some(other_file.clone()),
                            window,
                            cx,
                        )
                    }
                });
                let monitor = after_confirmation.as_ref().map(|_| {
                    let preflights = preflights.clone();
                    cx.subscribe(&view, move |_, _, event: &SessionsEvent, _| {
                        if let SessionsEvent::OpenShell { path, .. } = event {
                            preflights.borrow_mut().push(path.clone());
                        }
                    })
                });
                w.show_sessions(view, window, cx);
                (
                    live,
                    other,
                    conversation,
                    w.sessions().len(),
                    w.space().tabs.len(),
                    monitor,
                )
            });
            setup = Some((workspace.clone(), window.window_handle(), before));
        });
        let (workspace, window, (live, other, conversation, sessions, tabs, _monitor)) =
            setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        if after_confirmation.is_some() {
            pet_event(&other, serde_json::json!({"type": "agent_start"}), &mut cx);
        }
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let row = cx.debug_bounds("session-row-0").unwrap().center();
        cx.simulate_click(row, Modifiers::none());
        cx.run_until_parked();
        if let Some(path) = after_confirmation {
            cx.update(|window, cx| {
                assert!(window.has_active_dialog(cx));
                assert!(workspace.read(cx).overlay.is_some());
                assert_eq!(other.read(cx).conversation(), conversation);
            });
            assert_eq!(*preflights.borrow(), [Some(file.clone())]);
            MirrorFixture::write_session(&path, &cwd, "open");
            cx.update(|window, cx| {
                window.dispatch_action(
                    Box::new(gpui_kit::base::actions::Confirm { secondary: false }),
                    cx,
                );
            });
            cx.run_until_parked();
            assert_eq!(*preflights.borrow(), [Some(file.clone()), Some(path)]);
        }
        cx.update(|window, cx| {
            let w = workspace.read(cx);
            assert!(w.overlay.is_none());
            assert_eq!(other.read(cx).session_file(), Some(other_file));
            assert_eq!(other.read(cx).conversation(), conversation);
            assert!(!w.space().tabs[tabs - 1].is_built());
            if let Some(pane) = live {
                assert_eq!(w.sessions().len(), sessions);
                assert_eq!(w.space().tabs.len(), tabs);
                assert_eq!(w.focused_pane(), Some(pane));
                assert!(w.panes[&pane].item.focus.contains_focused(window, cx));
            } else {
                assert_eq!(w.sessions().len(), sessions + 1);
                assert_eq!(w.space().tabs.len(), tabs + 1);
                let active = w.active_session().unwrap();
                assert_eq!(active.read(cx).session_file(), Some(file));
                assert_eq!(active.read(cx).cwd(), &cwd);
            }
        });
    }

    #[gpui::test]
    fn history_session_drop_resumes_at_an_edge_and_centers_right(cx: &mut TestAppContext) {
        use super::super::{DropZone, PaneKind, PaneTree, SplitAxis};
        let fixture = MirrorFixture::new();
        let (edge_file, cwd) = fixture.history_session("edge");
        let (center_file, _) = fixture.history_session("center");
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, None, window, cx);
                let tab = w.tab().unwrap().id;
                for (path, zone, leaves) in [
                    (&edge_file, DropZone::Top, vec![Some(&edge_file), None]),
                    (
                        &center_file,
                        DropZone::Center,
                        vec![Some(&edge_file), None, Some(&center_file)],
                    ),
                ] {
                    assert!(w.can_drop_session(path, target, cx));
                    w.drop_session(path, &cwd, target, zone, window, cx);
                    let agent = w.active_session().expect("the new agent is focused");
                    assert_eq!(agent.read(cx).cwd(), &cwd);
                    assert_eq!(agent.read(cx).session_file().as_ref(), Some(path));
                    assert_eq!(w.tab().unwrap().id, tab);
                    let snapshot = w.snapshot(cx);
                    let tabs = &snapshot.workspaces[0].tabs;
                    assert_eq!(tabs.len(), 1);
                    let layout = &tabs[0].layout;
                    assert!(
                        layout
                            .leaves()
                            .iter()
                            .all(|pane| pane.kind == PaneKind::Agent)
                    );
                    assert_eq!(
                        layout
                            .leaves()
                            .iter()
                            .map(|p| p.session.as_ref())
                            .collect::<Vec<_>>(),
                        leaves
                    );
                    let PaneTree::Split {
                        axis: SplitAxis::Vertical,
                        second,
                        ..
                    } = layout
                    else {
                        panic!("the edge drop splits above the target");
                    };
                    if zone == DropZone::Center {
                        assert!(matches!(
                            second.as_ref(),
                            PaneTree::Split {
                                axis: SplitAxis::Horizontal,
                                ..
                            }
                        ));
                    }
                }
            });
        });
    }

    #[gpui::test]
    fn history_session_drop_mirrors_the_live_agent_and_refuses_it_in_the_same_tab(
        cx: &mut TestAppContext,
    ) {
        use super::super::{DropZone, PaneTree};
        let fixture = MirrorFixture::new();
        let (file, cwd) = fixture.history_session("live");
        std::fs::create_dir(fixture.0.join("sub")).unwrap();
        let alias = fixture
            .0
            .join("sub")
            .join("..")
            .join(file.file_name().unwrap());
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, Some(file.clone()), window, cx);
                let source_agent = w.active_session().unwrap();
                let target = mirror_test_agent(w, None, window, cx);
                let destination = w.tab().unwrap().id;
                // A saved-but-unbuilt copy must not be built or start a backend.
                let mut saved = fixture.saved_agent();
                saved.session = Some(file.clone());
                mirror_test_saved_tab(w, PaneTree::Leaf(saved));
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                assert!(w.can_drop_session(&alias, target, cx));
                w.drop_session(&alias, &cwd, target, DropZone::Left, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, source);
                assert_eq!(w.active_session(), Some(source_agent));
                assert_eq!(w.sessions().len(), 2);
                assert_eq!(w.tab().unwrap().id, destination);
                assert_eq!(w.tab().unwrap().leaves(), [mirror, target]);
                assert!(!w.space().tabs[2].is_built());
                let after = w.snapshot(cx).workspaces[0].tabs.clone();
                assert_eq!(after.len(), before.len());
                assert_eq!(after[0], before[0]);
                assert_eq!(after[2], before[2]);
                assert_eq!(after[1].layout.leaves()[0].session.as_ref(), Some(&file));
                assert!(!w.can_drop_session(&alias, target, cx));
                let count = w.panes.len();
                let next_id = w.next_id;
                w.drop_session(&alias, &cwd, target, DropZone::Center, window, cx);
                assert_eq!(w.snapshot(cx).workspaces[0].tabs, after);
                assert_eq!(w.focused_pane(), Some(mirror));
                assert_eq!(w.panes.len(), count);
                assert_eq!(w.next_id, next_id);
            });
        });
    }

    #[gpui::test]
    fn history_session_drop_refuses_a_folder_or_unknown_or_missing_file(cx: &mut TestAppContext) {
        use super::super::DropZone;
        let fixture = MirrorFixture::new();
        let cwd = fixture.saved_agent().cwd;
        let (missing, unknown) = (
            fixture.0.join("missing.jsonl"),
            fixture.0.join("session.jsonl"),
        );
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, None, window, cx);
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                let count = w.panes.len();
                let next_id = w.next_id;
                for path in [&fixture.0, &unknown, &missing] {
                    assert!(!w.can_drop_session(path, target, cx));
                    w.drop_session(path, &cwd, target, DropZone::Center, window, cx);
                    assert_eq!(w.snapshot(cx).workspaces[0].tabs, before);
                    assert_eq!(w.focused_pane(), Some(target));
                    assert_eq!(w.panes.len(), count);
                    assert_eq!(w.next_id, next_id);
                }
            });
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn history_session_drop_does_not_start_another_writer_for_a_floating_agent(
        cx: &mut TestAppContext,
    ) {
        use super::super::DropZone;
        let fixture = MirrorFixture::new();
        let (file, cwd) = fixture.history_session("floating");
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let floating = w.remote_test_floating_agent(0, window, cx);
                floating.update(cx, |s, cx| s.resume_when_ready(file.clone(), cx));
                let target = mirror_test_agent(w, None, window, cx);
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                let next_id = w.next_id;
                assert!(!w.can_drop_session(&file, target, cx));
                w.drop_session(&file, &cwd, target, DropZone::Center, window, cx);
                assert_eq!(w.snapshot(cx).workspaces[0].tabs, before);
                assert_eq!(w.focused_pane(), Some(target));
                assert_eq!(floating.read(cx).session_file(), Some(file));
                assert_eq!(w.next_id, next_id);
            });
        });
    }

    #[gpui::test]
    fn history_session_drag_clears_the_overlay_and_reaches_the_pane(cx: &mut TestAppContext) {
        check_history_session_drag(cx, false, false, false);
    }

    #[gpui::test]
    fn history_session_drag_survives_release_before_redraw(cx: &mut TestAppContext) {
        check_history_session_drag(cx, false, true, false);
    }

    #[gpui::test]
    fn history_session_drag_resolves_shell_ids_and_disables_unresolved_rows(
        cx: &mut TestAppContext,
    ) {
        check_history_session_drag(cx, true, false, false);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn history_session_drag_does_not_open_a_second_writer_during_a_shell_switch(
        cx: &mut TestAppContext,
    ) {
        check_history_session_drag(cx, true, false, true);
    }

    fn check_history_session_drag(
        cx: &mut TestAppContext,
        shell: bool,
        immediate: bool,
        pending: bool,
    ) {
        use gpui_kit::{
            InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            VisualTestContext, point, px,
        };
        use pi_rpc::desktop_rpc::SessionEntry;

        use super::super::{DropZone, PaneTree, SplitAxis};
        use crate::features::sessions::SessionsView;

        let fixture = MirrorFixture::new();
        // The existing test backend acknowledges prompts containing review_mode
        // but never returns a Desktop widget result for the queued switch.
        let id = if pending { "review_mode" } else { "history" };
        let (file, cwd) = if shell {
            fixture.shell_session_with_duplicate_id(id)
        } else {
            fixture.history_session("history")
        };
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            window.replace_root(cx, |window, cx| {
                gpui_kit::base::Root::new(workspace.clone(), window, cx)
            });
            let target = workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, None, window, cx);
                let agent = w.active_session().unwrap();
                let view = cx.new(|cx| {
                    if shell {
                        let entries = [id, "absent"].map(|id| SessionEntry {
                            id: id.into(),
                            name: Some(id.into()),
                            modified: 0,
                            message_count: None,
                            first_message: String::new(),
                            project: gentle_core::sessions::project_name(&cwd),
                            current: false,
                        });
                        SessionsView::with_shell_rows_for_test(
                            fixture.0.clone(),
                            cwd.clone(),
                            entries.into(),
                            pending.then_some(agent.clone()),
                            window,
                            cx,
                        )
                    } else {
                        SessionsView::with_file_for_test(&file, None, window, cx)
                    }
                });
                w.show_sessions(view.clone(), window, cx);
                (target, agent, view)
            });
            setup = Some((workspace.clone(), window.window_handle(), target));
        });
        let (workspace, window, (target, agent, view)) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        let to = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            point(window.viewport_size().width / 2., px(80.))
        });
        let assert_split = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let w = workspace.read(cx);
                assert!(w.overlay.is_none());
                assert!(!cx.has_active_drag());
                assert_eq!(w.tab().unwrap().leaves().len(), 2);
                assert!(matches!(
                    w.tab().unwrap().built_tree(),
                    Some(PaneTree::Split {
                        axis: SplitAxis::Vertical,
                        ..
                    })
                ));
                let agent = w.active_session().unwrap().read(cx);
                assert_eq!(agent.session_file().as_ref(), Some(&file));
                assert_eq!(agent.cwd(), &cwd);
            });
        };
        if immediate {
            let at = cx.debug_bounds("session-row-0").unwrap().center();
            // VisualTestContext::simulate_* parks between events, allowing a redraw.
            cx.update(|window, cx| {
                let modifiers = Modifiers::none();
                let button = MouseButton::Left;
                window.dispatch_event(
                    MouseDownEvent {
                        position: at,
                        modifiers,
                        button,
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseMoveEvent {
                        position: to,
                        modifiers,
                        pressed_button: Some(button),
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        position: to,
                        modifiers,
                        button,
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
            });
            assert_split(&mut cx);
            return;
        }
        let start_drag = |cx: &mut VisualTestContext, row| {
            let at = cx.debug_bounds(row).expect("the session row").center();
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(
                at + point(px(20.), px(0.)),
                Some(MouseButton::Left),
                Modifiers::none(),
            );
        };
        #[cfg(unix)]
        if pending {
            use crate::features::session::{ReadSupport, TestBackend};
            use pi_rpc::desktop_rpc::{DesktopMethod, PROMPT_COMMAND, SCHEMA, WIDGET_KEY};
            use pi_rpc::{Incoming, UiMethod, UiRequest};
            use serde_json::{Value, json};

            let backend = TestBackend::start(&agent, &mut cx);
            agent.update_in(&mut cx, |agent, window, cx| {
                let probe = agent.expect_desktop_capabilities_for_test();
                let seq: u64 = probe.strip_prefix("desktop-").unwrap().parse().unwrap();
                let widget = |id: String, data: Value| Incoming::Ui(UiRequest {
                    id: "desktop".into(),
                    timeout: None,
                    method: UiMethod::SetWidget {
                        key: WIDGET_KEY.into(),
                        placement: None,
                        lines: Some(vec![json!({"schema": SCHEMA, "kind": "response", "requestId": id, "ok": true, "data": data}).to_string()]),
                    },
                });
                agent.receive_for_test(vec![
                    widget(probe, json!({"schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                        "methods": ["capabilities", "get_snapshot", "switch_session"], "events": []})),
                    widget(format!("desktop-{}", seq + 1), json!({"schema": SCHEMA, "sequence": 1, "state": {}})),
                ], window, cx);
                assert_eq!(agent.read_support(DesktopMethod::SwitchSession), ReadSupport::Rpc);
            });
            let before =
                cx.update(|_, cx| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone());
            let row = cx.debug_bounds("session-row-0").unwrap().center();
            cx.simulate_click(row, Modifiers::none());
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(view.read(cx).shell_switch_pending_for_test());
                assert_eq!(agent.read(cx).session_file(), None);
                window.draw(cx).clear(cx);
            });
            start_drag(&mut cx, "session-row-0");
            let started = cx.update(|_, cx| cx.has_active_drag());
            cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            let after = cx.update(|_, cx| {
                let w = workspace.read(cx);
                (
                    w.sessions().len(),
                    w.snapshot(cx).workspaces[0].tabs.clone(),
                    w.focused_pane(),
                    cx.has_active_drag(),
                )
            });
            backend.stop(&agent, &mut cx);
            assert_eq!(after, (1, before, Some(target), false));
            assert!(!started);
            return;
        }
        #[cfg(not(unix))]
        let _ = (agent, view);
        if shell {
            start_drag(&mut cx, "session-row-1");
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            cx.update(|_, cx| {
                let w = workspace.read(cx);
                assert!(
                    w.overlay.is_some(),
                    "an unresolved shell row cannot start a drag"
                );
                assert!(!cx.has_active_drag());
                assert_eq!(w.tab().unwrap().leaves(), [target]);
            });
        }
        start_drag(&mut cx, "session-row-0");
        cx.update(|window, cx| {
            assert!(
                workspace.read(cx).overlay.is_none(),
                "Sessions must release its backdrop when the drag starts"
            );
            window.draw(cx).clear(cx);
        });
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.update(|_, cx| assert_eq!(workspace.read(cx).drop_hint, Some((target, DropZone::Top))));
        let release = if shell {
            to
        } else {
            cx.update(|window, _| point(to.x, window.viewport_size().height / 2.))
        };
        cx.simulate_mouse_up(release, MouseButton::Left, Modifiers::none());
        assert_split(&mut cx);
        if !shell {
            let peers = workspace.update_in(&mut cx, |w, window, cx| {
                let source_tab = w.tab().unwrap().id;
                let original = w.focused_pane().unwrap();
                let agent = w.active_session().unwrap();
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(source_tab, target, DropZone::Right, window, cx);
                assert_eq!(w.active_session(), Some(agent));
                [original, w.focused_pane().unwrap()]
            });
            for shown in peers {
                let before = workspace.update_in(&mut cx, |w, window, cx| {
                    w.reveal_pane(shown, window, cx);
                    let current = w.active_session().unwrap().read(cx).session_file();
                    let view =
                        cx.new(|cx| SessionsView::with_file_for_test(&file, current, window, cx));
                    w.show_sessions(view, window, cx);
                    w.snapshot(cx).workspaces[0].tabs.clone()
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let row = cx.debug_bounds("session-row-0").unwrap().center();
                cx.simulate_click(row, Modifiers::none());
                cx.update(|_, cx| {
                    let w = workspace.read(cx);
                    assert!(
                        w.overlay.is_none(),
                        "clicking the current session still closes Sessions"
                    );
                    assert_eq!(w.focused_pane(), Some(shown));
                    assert_eq!(w.snapshot(cx).workspaces[0].tabs, before);
                });
            }
        }
    }

    #[gpui::test]
    fn agent_mirror_drop_shares_identity_keeps_source_and_saves_the_same_file(
        cx: &mut TestAppContext,
    ) {
        use super::super::{DropZone, PaneTree, SplitAxis};
        let fixture = MirrorFixture::new();
        let file = fixture.saved_agent().session;
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, file.clone(), window, cx);
                let source_tab = w.tab().unwrap().id;
                let target = mirror_test_agent(w, None, window, cx);
                let destination = w.tab().unwrap().id;
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                assert!(w.can_drop_tab(source_tab, target, cx));
                w.drop_tab(source_tab, target, DropZone::Top, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, source);
                assert_eq!(w.panes[&mirror].session, w.panes[&source].session);
                assert_eq!(w.space().tabs.len(), 2);
                assert_eq!(w.space().tabs[0].id, source_tab);
                assert_eq!(w.tab().unwrap().id, destination);
                assert_eq!(w.tab().unwrap().leaves(), vec![mirror, target]);
                let saved = &w.snapshot(cx).workspaces[0].tabs;
                assert_eq!(saved[0], before[0]);
                assert_eq!(saved[0].layout.leaves()[0].session, file);
                assert_eq!(saved[1].layout.leaves()[0].session, file);
                assert!(matches!(
                    saved[1].layout,
                    PaneTree::Split {
                        axis: SplitAxis::Vertical,
                        ..
                    }
                ));
                let session = w.panes[&source].session.as_ref().unwrap();
                assert_eq!(
                    w.sessions()
                        .iter()
                        .filter(|agent| *agent == session)
                        .count(),
                    1
                );
                assert_eq!(w.sessions().len(), 2);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_drop_builds_an_unbuilt_source_and_centers_right(cx: &mut TestAppContext) {
        use super::super::{DropZone, PaneTree, SplitAxis};
        let fixture = MirrorFixture::new();
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, None, window, cx);
                let source = mirror_test_saved_tab(w, PaneTree::Leaf(fixture.saved_agent()));
                assert!(w.can_drop_tab(source, target, cx));
                w.drop_tab(source, target, DropZone::Center, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_eq!(w.tab().unwrap().leaves(), [target, mirror]);
                assert!(matches!(
                    w.tab().unwrap().built_tree(),
                    Some(PaneTree::Split {
                        axis: SplitAxis::Horizontal,
                        ..
                    })
                ));
                assert_eq!(w.space().tabs.len(), 2);
                assert_eq!(w.space().tabs[1].id, source);
                assert_eq!(
                    w.tab_agents(&w.space().tabs[1]).next(),
                    w.panes[&mirror].session.as_ref()
                );
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_drop_refuses_a_tab_that_already_shows_the_agent(cx: &mut TestAppContext) {
        use super::super::{DropZone, PaneTree};
        let fixture = MirrorFixture::new();
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, fixture.saved_agent().session, window, cx);
                let own = w.tab().unwrap().id;
                let lazy = mirror_test_saved_tab(w, PaneTree::Leaf(fixture.saved_agent()));
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                let count = w.panes.len();
                for source in [own, lazy] {
                    assert!(!w.can_drop_tab(source, target, cx));
                    w.drop_tab(source, target, DropZone::Center, window, cx);
                    assert_eq!(w.snapshot(cx).workspaces[0].tabs, before);
                    assert_eq!(w.focused_pane(), Some(target));
                    assert_eq!(w.panes.len(), count);
                }
                assert!(!w.space().tabs[1].is_built());
                w.ensure_tab_built(0, 1, window, cx);
                assert_eq!(
                    w.tab_agents(&w.space().tabs[1]).next(),
                    w.panes[&target].session.as_ref()
                );
                let built = w.snapshot(cx).workspaces[0].tabs.clone();
                assert!(!w.can_drop_tab(lazy, target, cx));
                w.drop_tab(lazy, target, DropZone::Center, window, cx);
                assert_eq!(w.snapshot(cx).workspaces[0].tabs, built);
                assert_eq!(w.focused_pane(), Some(target));
                assert_eq!(w.panes.len(), count + 1);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_close_keeps_the_busy_agent_alive_until_the_last_peer(cx: &mut TestAppContext) {
        use super::super::{DropZone, SessionEvent};
        use gpui_kit::{VisualTestContext, component::WindowExt as _};
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            let (source, target, mirror, weak) = workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, None, window, cx);
                let source_tab = w.tab().unwrap().id;
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(source_tab, target, DropZone::Right, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(
                    mirror, target,
                    "another tab must be able to mirror the agent"
                );
                let session = w.panes[&source].session.as_ref().unwrap();
                session.update(cx, |session, _| session.expect_reply_for_test());
                assert!(session.read(cx).busy());
                assert!(w.busy_titles([source], cx).is_empty());
                assert!(w.busy_titles([mirror], cx).is_empty());
                assert_eq!(w.busy_titles([source, mirror], cx).len(), 1);
                let weak = session.downgrade();
                session.update(cx, |_, cx| cx.emit(SessionEvent::CloseRequested));
                (source, target, mirror, weak)
            });
            setup = Some((
                workspace.clone(),
                window.window_handle(),
                source,
                target,
                mirror,
                weak,
            ));
        });
        let (workspace, window, source, target, mirror, weak) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        workspace.update_in(&mut cx, |w, window, cx| {
            // The focused mirror, not the original, gets Ctrl+C's CloseRequested.
            assert_eq!(w.tab().unwrap().leaves(), [target]);
            assert!(!w.panes.contains_key(&mirror));
            assert!(!window.has_active_dialog(cx));
            assert_eq!(w.panes[&source].session.as_ref(), weak.upgrade().as_ref());
            assert_eq!(w.busy_titles([source], cx).len(), 1);
            w.close_pane(source, window, cx);
            assert!(window.has_active_dialog(cx));
            assert!(w.panes.contains_key(&source));
        });
    }

    #[gpui::test]
    fn agent_mirror_events_reach_both_panes_once_and_follow_the_survivor(cx: &mut TestAppContext) {
        use super::super::{DropZone, SessionEvent};
        use gentle_core::notifications::Alert::TurnEnded;
        use gpui_kit::VisualTestContext;
        let fixture = MirrorFixture::new();
        let file = fixture.saved_agent().session.unwrap();
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            window.activate_window();
            let (source, target, mirror, session) = workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, None, window, cx);
                let tab = w.tab().unwrap().id;
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(tab, target, DropZone::Right, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, target);
                w.focus_pane(target, window, cx);
                (
                    source,
                    target,
                    mirror,
                    w.panes[&source].session.clone().unwrap(),
                )
            });
            setup = Some((
                workspace.clone(),
                window.window_handle(),
                source,
                target,
                mirror,
                session,
            ));
        });
        let (workspace, window, source, target, mirror, session) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        session.update(&mut cx, |session, cx| {
            session.resume_when_ready(file.clone(), cx);
            cx.emit(SessionEvent::ChromeChanged);
            cx.emit(SessionEvent::Alert(TurnEnded));
        });
        cx.run_until_parked();
        workspace.update_in(&mut cx, |w, window, cx| {
            for id in [source, mirror] {
                assert_eq!(w.panes[&id].session_file.as_ref(), Some(&file));
                assert!(w.panes[&id].unseen_completion.is_some());
            }
            assert_eq!(
                w.notices
                    .read(cx)
                    .iter()
                    .filter(|notice| notice.alert)
                    .count(),
                1
            );
            assert!(window.is_window_active());
            w.focus_pane(mirror, window, cx);
            w.acknowledge_completion(window);
            assert!(w.panes[&source].unseen_completion.is_none());
            assert!(w.panes[&mirror].unseen_completion.is_none());
            session.update(cx, |_, cx| cx.emit(SessionEvent::Alert(TurnEnded)));
        });
        workspace.update_in(&mut cx, |w, window, cx| {
            assert!(w.panes[&source].unseen_completion.is_none());
            assert!(w.panes[&mirror].unseen_completion.is_none());
            w.activate(0, window, cx);
            session.update(cx, |_, cx| cx.emit(SessionEvent::CloseRequested));
        });
        cx.run_until_parked();
        workspace.update_in(&mut cx, |w, _, cx| {
            assert!(!w.panes.contains_key(&source));
            assert_eq!(w.tab().unwrap().leaves(), [target, mirror]);
            session.update(cx, |_, cx| cx.emit(SessionEvent::CloseRequested));
        });
        cx.run_until_parked();
        workspace.read_with(&cx, |w, _| assert_eq!(w.tab().unwrap().leaves(), [target]));
    }

    #[gpui::test]
    fn agent_mirror_restore_shares_saved_session_and_skips_duplicate_leaves(
        cx: &mut TestAppContext,
    ) {
        use super::super::{PaneTree, SplitAxis};
        let fixture = MirrorFixture::new();
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let leaf = PaneTree::Leaf(fixture.saved_agent());
                mirror_test_saved_tab(w, leaf.clone());
                mirror_test_saved_tab(
                    w,
                    PaneTree::Split {
                        axis: SplitAxis::Horizontal,
                        ratio: 0.5,
                        first: Box::new(leaf.clone()),
                        second: Box::new(leaf),
                    },
                );
                w.ensure_tab_built(0, 0, window, cx);
                w.ensure_tab_built(0, 1, window, cx);
                let tabs = &w.space().tabs;
                let first = w.tab_agents(&tabs[0]).next().unwrap();
                let second = w.tab_agents(&tabs[1]).next().unwrap();
                assert_eq!(
                    first, second,
                    "restoring a peer must not create a second agent"
                );
                assert_eq!(w.sessions(), std::slice::from_ref(first));
                assert_eq!(tabs[0].leaves().len(), 1);
                assert_eq!(tabs[1].leaves().len(), 1);
                assert_eq!(w.panes.len(), 2);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_reopen_reuses_the_agent_but_skips_a_peer_already_in_the_tab(
        cx: &mut TestAppContext,
    ) {
        use super::super::DropZone;
        let fixture = MirrorFixture::new();
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, fixture.saved_agent().session, window, cx);
                let tab = w.tab().unwrap().id;
                let target = mirror_test_agent(w, None, window, cx);
                let drop = |w: &mut Workspace,
                            window: &mut Window,
                            cx: &mut gpui_kit::Context<Workspace>| {
                    w.drop_tab(tab, target, DropZone::Center, window, cx);
                    let peer = w.focused_pane().unwrap();
                    assert_ne!(peer, target);
                    peer
                };
                let peer = drop(w, window, cx);
                w.close_pane(peer, window, cx);
                w.reopen_closed(window, cx);
                let reopened = w.focused_pane().unwrap();
                assert_eq!(w.tab().unwrap().leaves(), [target, reopened]);
                assert_eq!(w.panes[&reopened].session, w.panes[&source].session);
                w.close_pane(reopened, window, cx);
                let peer = drop(w, window, cx);
                let before = w.snapshot(cx).workspaces[0].tabs.clone();
                w.reopen_closed(window, cx);
                assert_eq!(w.snapshot(cx).workspaces[0].tabs, before);
                assert_eq!(w.tab().unwrap().leaves(), [target, peer]);
                assert_eq!(w.focused_pane(), Some(peer));
                assert_eq!(w.panes.len(), 3);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_delete_workspace_does_not_warn_if_a_busy_peer_survives(
        cx: &mut TestAppContext,
    ) {
        use super::super::DropZone;
        use gpui_kit::{VisualTestContext, component::WindowExt as _};
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            window.replace_root(cx, |window, cx| {
                let view = cx.new(|_| Invisible);
                gpui_kit::base::Root::new(view, window, cx)
            });
            let home = workspace.update(cx, |w, cx| {
                let source = mirror_test_agent(w, None, window, cx);
                let tab = w.tab().unwrap().id;
                let root = w.space().root.clone();
                let home = w.push_space(Some("Peer".into()), root);
                w.switch_workspace(home, window, cx);
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(tab, target, DropZone::Center, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, target);
                w.panes[&source]
                    .session
                    .as_ref()
                    .unwrap()
                    .update(cx, |session, _| {
                        session.expect_reply_for_test();
                    });
                w.confirm_delete_workspace(0, window, cx);
                assert!(window.has_active_dialog(cx));
                assert_eq!(w.spaces.len(), 2);
                home
            });
            setup = Some((workspace.clone(), window.window_handle(), home));
        });
        let (workspace, window, home) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        let warning = crate::shared::i18n::t("1 agent is working and will stop.");
        assert!(cx.debug_bounds(warning).is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        workspace.update_in(&mut cx, |w, window, cx| {
            assert_eq!(w.spaces.len(), 2);
            let busy = w
                .tab_agents(w.tab().unwrap())
                .find(|agent| agent.read(cx).busy())
                .unwrap()
                .clone();
            w.delete_workspace(0, window, cx);
            assert_eq!(
                w.sessions().iter().filter(|agent| *agent == &busy).count(),
                1
            );
            let spare = w.push_space(Some("Spare".into()), w.space().root.clone());
            assert_eq!(spare, home);
            w.confirm_delete_workspace(0, window, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(warning).is_some());
    }

    #[gpui::test]
    fn agent_mirror_reopen_after_tab_transfer_never_tiles_two_peers(cx: &mut TestAppContext) {
        use super::super::PaneKind;
        let fixture = MirrorFixture::new();
        let saved = fixture.saved_agent();
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                w.space_mut().root = saved.cwd.clone();
                let first = mirror_test_agent(w, saved.session.clone(), window, cx);
                let tab = w.tab().unwrap().id;
                w.split_with_kind(PaneKind::Agent, window, cx);
                let second = w.focused_pane().unwrap();
                assert_eq!(w.tab().unwrap().leaves(), [first, second]);
                w.close_pane(first, window, cx);
                let session = w.panes[&second].session.clone().unwrap();
                session.update(cx, |view, cx| {
                    view.resume_when_ready(saved.session.unwrap(), cx)
                });
                let destination = w.push_space(Some("Moved".into()), saved.cwd.clone());
                w.move_tab_to_workspace(tab, destination, window, cx);
                assert_eq!(w.current, destination);
                assert_eq!(w.tab().unwrap().id, tab);

                w.reopen_closed(window, cx);

                for tab in w.spaces.iter().flat_map(|space| &space.tabs) {
                    let mut seen = std::collections::HashSet::new();
                    assert!(
                        w.tab_agents(tab)
                            .all(|agent| seen.insert(agent.entity_id())),
                        "reopen tiled two panes of one session in tab {}",
                        tab.id
                    );
                }
                assert!(w.spaces[0].tabs.is_empty());
                assert_eq!(w.current, destination);
                assert_eq!(w.tab().unwrap().id, tab);
                assert_eq!(w.tab().unwrap().leaves(), [second]);
                assert_eq!(w.tab_agents(w.tab().unwrap()).next(), Some(&session));
                assert_eq!(w.panes.len(), 1);
            });
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn agent_mirror_symlink_alias_refuses_tiling_and_reuses_the_agent(cx: &mut TestAppContext) {
        use super::super::{DropZone, PaneTree, SavedPane};

        let fixture = MirrorFixture::new();
        let saved = fixture.saved_agent();
        let link = fixture.0.join("alias.jsonl");
        std::os::unix::fs::symlink(saved.session.as_ref().unwrap(), &link).unwrap();
        let alias = SavedPane {
            session: Some(link),
            ..saved.clone()
        };
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let target = mirror_test_agent(w, saved.session, window, cx);
                let agent = w.active_session().unwrap();
                let source = mirror_test_saved_tab(w, PaneTree::Leaf(alias));

                // No drop hint for the same agent under another name.
                assert!(!w.can_drop_tab(source, target, cx));
                w.drop_tab(source, target, DropZone::Center, window, cx);
                assert_eq!(w.tab().unwrap().leaves(), [target]);

                w.ensure_tab_built(0, 1, window, cx);
                assert_eq!(w.tab_agents(&w.space().tabs[1]).next(), Some(&agent));
                assert_eq!(w.sessions(), [agent]);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_restore_recognizes_an_alternate_path_to_the_same_file(cx: &mut TestAppContext) {
        use super::super::PaneTree;
        let fixture = MirrorFixture::new();
        std::fs::create_dir(fixture.0.join("sub")).unwrap();
        let first = fixture.saved_agent();
        let alternate = super::super::SavedPane {
            session: Some(fixture.0.join("sub").join("..").join("session.jsonl")),
            ..first.clone()
        };
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| {
                let original_tab = mirror_test_saved_tab(w, PaneTree::Leaf(first));
                let alternate_tab = mirror_test_saved_tab(w, PaneTree::Leaf(alternate));
                w.ensure_tab_built(0, 0, window, cx);
                w.ensure_tab_built(0, 1, window, cx);
                let tabs = &w.space().tabs;
                assert_eq!([tabs[0].id, tabs[1].id], [original_tab, alternate_tab]);
                assert_ne!(tabs[0].leaves(), tabs[1].leaves());
                let original = w.tab_agents(&tabs[0]).next().unwrap();
                let alias = w.tab_agents(&tabs[1]).next().unwrap();
                assert_eq!(original, alias, "path aliases must share a single agent");
                assert_eq!(w.sessions(), std::slice::from_ref(original));
                assert_eq!(w.panes.len(), 2);
            });
        });
    }

    #[gpui::test]
    fn agent_mirror_new_in_workspace_uses_the_focused_peers_workspace(cx: &mut TestAppContext) {
        use super::super::{DropZone, SessionEvent};
        use gpui_kit::VisualTestContext;
        let fixture = MirrorFixture::new();
        // Changing cwd restarts an already-started agent; neither folder exists.
        let original = fixture.0.join("original-missing");
        let shown = fixture.0.join("shown-missing");
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            let session = workspace.update(cx, |w, cx| {
                w.space_mut().root = original.clone();
                let source = mirror_test_agent(w, None, window, cx);
                let tab = w.tab().unwrap().id;
                let destination = w.push_space(Some("Shown".into()), shown.clone());
                w.switch_workspace(destination, window, cx);
                let target = mirror_test_agent(w, None, window, cx);
                w.drop_tab(tab, target, DropZone::Center, window, cx);
                let mirror = w.focused_pane().unwrap();
                assert_ne!(mirror, target);
                let session = w.panes[&source].session.clone().unwrap();
                assert_eq!(w.panes[&mirror].session.as_ref(), Some(&session));
                assert_eq!(session.read(cx).cwd(), &original);
                session.update(cx, |_, cx| cx.emit(SessionEvent::NewInWorkspace));
                session
            });
            setup = Some((workspace.clone(), session, window.window_handle()));
        });
        let (_workspace, session, window) = setup.unwrap();
        let cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        session.read_with(&cx, |session, _| assert_eq!(session.cwd(), &shown));
    }

    #[gpui::test]
    fn agent_mirror_delete_workspace_warns_for_an_agent_waiting_for_an_answer(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{VisualTestContext, component::WindowExt as _};
        let mut setup = None;
        with_workspace(cx, |workspace, window, cx| {
            window.replace_root(cx, |window, cx| {
                let view = cx.new(|_| Invisible);
                gpui_kit::base::Root::new(view, window, cx)
            });
            let session = workspace.update(cx, |w, cx| {
                let pane = mirror_test_agent(w, None, window, cx);
                w.push_space(Some("Keep".into()), w.space().root.clone());
                w.panes[&pane].session.clone().unwrap()
            });
            setup = Some((workspace.clone(), session, window.window_handle()));
        });
        let (workspace, session, window) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        pet_ask_question(&session, &mut cx);
        workspace.update_in(&mut cx, |w, window, cx| {
            assert!(session.read(cx).needs_you());
            assert!(
                !session.read(cx).busy(),
                "a waiting-only agent must also be protected"
            );
            w.confirm_delete_workspace(0, window, cx);
            assert!(window.has_active_dialog(cx));
        });
        cx.run_until_parked();
        let warning = crate::shared::i18n::t("1 agent is working and will stop.");
        assert!(cx.debug_bounds(warning).is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        workspace.read_with(&cx, |w, _| {
            assert_eq!(w.spaces.len(), 2);
            assert_eq!(w.sessions(), [session]);
        });
    }

    #[gpui::test]
    fn dropping_a_browser_tab_on_a_pane_opens_a_tab_with_its_page(cx: &mut TestAppContext) {
        use crate::features::workspace::{DropZone, PaneFactories, PaneItem, PaneKind};
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let factories = PaneFactories {
                file: Some(std::rc::Rc::new(|_, _, cx| PaneItem {
                    kind: PaneKind::File,
                    view: cx.new(|_| Invisible).into(),
                    focus: cx.focus_handle(),
                    title: std::rc::Rc::new(|_| "File".into()),
                    unsaved: None,
                })),
                ..PaneFactories::get(cx)
            };
            cx.set_global(factories);
            let file =
                std::env::temp_dir().join(format!("drag-browser-{}.txt", std::process::id()));
            std::fs::write(&file, "a").unwrap();
            let (browser, target) = workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let browser = w.space().tabs[w.space().active].id;
                w.open_file_in_tab(file.clone(), window, cx);
                (browser, w.focused_pane().unwrap())
            });
            let tabs = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            let before = tabs(cx);
            for zone in [DropZone::Left, DropZone::Center] {
                workspace.update(cx, |w, cx| w.drop_tab(browser, target, zone, window, cx));
            }
            let after = tabs(cx);
            // The file's tab keeps its single pane; each drop is a new tab
            // showing the same page, and the dragged tab stays.
            assert_eq!(after.len(), 4);
            assert_eq!(after[..2], before[..]);
            for copy in &after[2..] {
                let panes = copy.layout.leaves();
                assert_eq!(panes.len(), 1);
                assert_eq!(panes[0].kind, PaneKind::Browser);
                assert_eq!(panes[0].browser, before[0].layout.leaves()[0].browser);
            }
            let _ = std::fs::remove_file(&file);
        });
    }

    #[gpui::test]
    fn dropping_a_file_on_a_pane_opens_it_at_the_zone(cx: &mut TestAppContext) {
        use crate::features::workspace::{DropZone, PaneFactories, PaneItem, PaneKind, SplitAxis};
        use crate::shared::pane::PaneTree;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let factories = PaneFactories {
                file: Some(std::rc::Rc::new(|_, _, cx| PaneItem {
                    kind: PaneKind::File,
                    view: cx.new(|_| Invisible).into(),
                    focus: cx.focus_handle(),
                    title: std::rc::Rc::new(|_| "File".into()),
                    unsaved: None,
                })),
                ..PaneFactories::get(cx)
            };
            cx.set_global(factories);
            let dir = std::env::temp_dir().join(format!("drag-file-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
            std::fs::write(&a, "a").unwrap();
            std::fs::write(&b, "b").unwrap();
            let target = workspace.update(cx, |w, cx| {
                w.open_file_in_tab(a.clone(), window, cx);
                w.focused_pane().unwrap()
            });
            let tabs = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            // A folder is not a pane: nothing changes.
            let before = tabs(cx);
            workspace.update(cx, |w, cx| {
                w.drop_file(dir.clone(), target, DropZone::Top, window, cx)
            });
            assert_eq!(tabs(cx), before);
            workspace.update(cx, |w, cx| {
                w.drop_file(b.clone(), target, DropZone::Top, window, cx)
            });
            let saved = tabs(cx);
            assert_eq!(saved.len(), 1);
            let paths: Vec<_> = saved[0]
                .layout
                .leaves()
                .into_iter()
                .map(|pane| pane.path.clone().unwrap())
                .collect();
            assert_eq!(paths, vec![b.clone(), a.clone()]);
            assert!(matches!(
                saved[0].layout,
                PaneTree::Split {
                    axis: SplitAxis::Vertical,
                    ..
                }
            ));
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[gpui::test]
    fn chooser_defers_restored_browser_tabs_until_selection(cx: &mut TestAppContext) {
        use crate::features::workspace::{PaneTree, SavedTab, Tab, TabState};
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                let root = w.space().root.clone();
                w.space_mut().root = root.join(format!("missing-browser-root-{}", std::process::id()));
                let valid = w.push_space(Some("Saved".into()), root.clone());
                for url in ["about:blank", "https://example.invalid/"] {
                    let pane = serde_json::from_value(json!({
                        "kind": "browser", "cwd": root, "browser": {"url": url, "profile": "private"}
                    })).unwrap();
                    let id = w.alloc_id();
                    w.spaces[valid].tabs.push(Tab {
                        id,
                        pinned: false,
                        state: TabState::Unbuilt(SavedTab {
                            layout: PaneTree::Leaf(pane),
                            focused: 0,
                            pinned: false,
                        }),
                    });
                }
                w.open_startup(None, None, None, None, window, cx);
                assert!(w.browser_tabs(cx).is_empty());
                w.switch_workspace(valid, window, cx);
                let tabs = w.browser_tabs(cx);
                assert_eq!(tabs.len(), 2, "inactive browser tabs must also be addressable");
                assert_eq!(tabs[0]["shown"], true);
                assert_eq!(tabs[1]["shown"], false);
            });
        });
    }

    #[gpui::test]
    fn browser_tab_restore_repairs_split_layout_and_reopens_whole(cx: &mut TestAppContext) {
        use crate::features::workspace::{PaneTree, SavedTab, SplitAxis, Tab, TabState};
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let saved = |url, profile| -> crate::features::workspaces::SavedPane {
                serde_json::from_value(json!({
                "kind": "browser", "cwd": std::env::temp_dir(), "browser": {"url": url, "profile": profile}
            })).unwrap()
            };
            let first = saved("https://example.com/", "private");
            let second = saved("about:blank", "agent");
            workspace.update(cx, |w, cx| {
                let id = w.alloc_id();
                w.space_mut().tabs.push(Tab {
                    id,
                    pinned: false,
                    state: TabState::Unbuilt(SavedTab {
                        layout: PaneTree::Split {
                            axis: SplitAxis::Horizontal,
                            ratio: 0.5,
                            first: Box::new(PaneTree::Leaf(first.clone())),
                            second: Box::new(PaneTree::Leaf(second.clone())),
                        },
                        focused: 0,
                        pinned: false,
                    }),
                });
                w.activate(0, window, cx);
            });
            let layouts = |cx: &App| {
                workspace.read(cx).snapshot(cx).workspaces[0]
                    .tabs
                    .iter()
                    .map(|tab| tab.layout.clone())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                layouts(cx),
                [
                    PaneTree::Leaf(first.clone()),
                    PaneTree::Leaf(second.clone())
                ]
            );
            workspace.update(cx, |w, cx| w.close_tab(0, window, cx));
            assert_eq!(layouts(cx), [PaneTree::Leaf(second.clone())]);
            workspace.update(cx, |w, cx| w.reopen_closed(window, cx));
            assert_eq!(layouts(cx), [PaneTree::Leaf(first), PaneTree::Leaf(second)]);
        });
    }

    /// The design canvas's URL carries its token: a browser tab showing it
    /// never writes it to the workspaces file.
    #[gpui::test]
    fn browser_tab_does_not_save_the_canvas_token(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let id = w.focused_pane().unwrap();
                let url = "http://127.0.0.1:59156/TestCanvasSecret/d/demo/";
                let notice = CanvasNotice::Open {
                    url: url.into(),
                    refreshed: false,
                };
                w.show_design_canvas(notice, id, window, cx);
                let panel = w.browser_view(id).unwrap().read(cx).panel().clone();
                panel.update(cx, |p, cx| p.navigate(url.into(), None, cx));
                let json = serde_json::to_string(&w.snapshot(cx)).unwrap();
                assert!(!json.contains("TestCanvasSecret"), "{json}");
                assert!(json.contains("about:blank"), "{json}");
            });
        });
    }

    /// On In my browser the canvas opens outside the app, with no card to
    /// compare against: its URL pasted into a browser tab is still not saved.
    #[gpui::test]
    fn browser_tab_does_not_save_a_canvas_opened_outside(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                let url = "http://127.0.0.1:59156/OutsideSecret/d/demo/";
                // What `show_design_canvas` records when it opens the canvas
                // outside (without starting a browser here).
                assert!(w.canvas_outside.opens(url, std::time::Instant::now()));
                w.open_browser_tab(window, cx);
                let id = w.focused_pane().unwrap();
                let panel = w.browser_view(id).unwrap().read(cx).panel().clone();
                panel.update(cx, |p, cx| p.navigate(url.into(), None, cx));
                let json = serde_json::to_string(&w.snapshot(cx)).unwrap();
                assert!(!json.contains("OutsideSecret"), "{json}");
            });
        });
    }

    /// A browser tab's chat: its `open` (named after the tab by the browser
    /// tool) loads the URL in that tab and opens no floating card.
    #[gpui::test]
    fn open_named_after_a_browser_tab_loads_in_that_tab(cx: &mut TestAppContext) {
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let id = w.focused_pane().unwrap();
                let name = crate::features::browser::BrowserView::tab_name(id);
                let url = "http://localhost:3000/";
                let (reply, _answer) = std::sync::mpsc::channel();
                w.browser_request(
                    json!({"op": "open", "name": name, "url": url}),
                    reply,
                    window,
                    cx,
                );
                assert!(w.stages.is_empty(), "no floating card");
                let panel = w.browser_view(id).unwrap().read(cx).panel().clone();
                assert_eq!(panel.read(cx).url(), url);
            });
        });
    }

    #[gpui::test]
    fn external_manual_open_rejects_profiles_before_mutating_the_tab(cx: &mut TestAppContext) {
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.open_browser_tab(window, cx);
                let id = w.focused_pane().unwrap();
                let name = crate::features::browser::BrowserView::tab_name(id);
                let panel = w.browser_view(id).unwrap().read(cx).panel().clone();
                let surface = panel.read(cx).surface().clone();
                surface.update(cx, |surface, cx| surface.test_external(cx));
                let identity = surface.read(cx).external_page().unwrap().identity();
                let (reply, answer) = std::sync::mpsc::channel();
                w.browser_request(
                    json!({"op": "open", "name": name, "url": "https://example.invalid/", "profile": "shared"}),
                    reply,
                    window,
                    cx,
                );
                assert_eq!(answer.try_recv(), Ok(json!({"error": {
                    "kind": "unsupported",
                    "message": "The external manual browser uses its own profile; omit profile from open."
                }})));
                assert!(w.stages.is_empty());
                assert!(!panel.read(cx).is_driven());
                assert_eq!(panel.read(cx).profile(cx).key(), "shared");
                assert_eq!(panel.read(cx).url(), "about:blank");
                assert_eq!(surface.read(cx).external_page().unwrap().identity(), identity);

                let (reply, _answer) = std::sync::mpsc::channel();
                w.browser_request(json!({"op": "open", "name": name}), reply, window, cx);
                assert!(panel.read(cx).is_driven(), "open without profile takes the existing tab");
                assert!(w.stages.is_empty());
                assert_eq!(surface.read(cx).external_page().unwrap().identity(), identity);
            });
        });
    }

    /// Any agent opens the external Chrome window without Users or Generate
    /// manual: a new browser tab (or the browser tab it names) drives it, with
    /// no paired chat or manual editor, and later ops address it by name.
    #[gpui::test]
    fn open_external_launches_the_controllable_browser_in_a_browser_tab(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Ok(())));
        with_manual_workspace(test, |workspace, _, cx| {
            let request = |op, cx: &mut gpui_kit::VisualTestContext| {
                let (reply, answer) = std::sync::mpsc::channel();
                workspace.update_in(cx, |w, window, cx| w.browser_request(op, reply, window, cx));
                cx.run_until_parked();
                answer.try_recv().expect("open answers once launched")
            };
            let url = "http://localhost:3000/";
            let answer = request(json!({"op": "open", "url": url, "external": true}), cx);
            let pane = workspace.read_with(cx, |w, _| w.focused_pane().unwrap());
            let tab = BrowserView::tab_name(pane);
            assert_eq!(answer, json!({"ok": {"tab": tab, "url": url}}));
            workspace.read_with(cx, |w, cx| {
                assert!(w.stages.is_empty(), "no floating card");
                assert_eq!(w.browser_tabs(cx).len(), 1);
                assert_eq!(w.browser_tabs(cx)[0]["url"], url);
                let view = w.browser_view(pane).expect("a browser tab");
                let view = view.read(cx);
                assert!(view.agent_session().is_none(), "no paired chat");
                assert!(!view.has_embedded_manual_editor());
                let panel = view.panel().read(cx);
                assert!(panel.is_driven());
                let surface = panel.surface().read(cx);
                assert!(
                    surface
                        .external_page()
                        .is_some_and(|page| !page.is_closed())
                );
            });
            assert_eq!(
                request(json!({"op": "release", "tab": tab}), cx),
                json!({"ok": {"released": tab}})
            );
            // An ordinary open of the page it shows doesn't load it again.
            let (reply, _answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(
                    json!({"op": "open", "name": tab, "url": url}),
                    reply,
                    window,
                    cx,
                )
            });
            cx.run_until_parked();
            workspace.read_with(cx, |w, cx| {
                let view = w.browser_view(pane).unwrap();
                let surface = view.read(cx).panel().read(cx).surface().read(cx);
                let sent = surface.external_page().unwrap().test_sent();
                assert!(
                    !sent.iter().any(|request| request.contains("__gentleMark")
                        || request.contains("Page.navigate")),
                    "no navigation: {sent:?}"
                );
            });

            // A browser tab's chat names its own tab: the window opens there.
            workspace.update_in(cx, |w, window, cx| w.open_browser_tab(window, cx));
            let plain = workspace.read_with(cx, |w, _| w.focused_pane().unwrap());
            let named = BrowserView::tab_name(plain);
            let answer = request(json!({"op": "open", "name": named, "external": true}), cx);
            assert_eq!(answer, json!({"ok": {"tab": named, "url": "about:blank"}}));
            workspace.read_with(cx, |w, cx| {
                assert_eq!(w.browser_tabs(cx).len(), 2);
                let view = w.browser_view(plain).unwrap();
                let surface = view.read(cx).panel().read(cx).surface().read(cx);
                assert!(surface.external_page().is_some());
            });
        });
    }

    #[gpui::test]
    fn open_external_failure_answers_it_and_leaves_no_tab(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Err("No browser for this test.")));
        with_manual_workspace(test, |workspace, _, cx| {
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(json!({"op": "open", "external": true}), reply, window, cx)
            });
            cx.run_until_parked();
            assert_eq!(
                answer.try_recv(),
                Ok(
                    json!({"error": {"kind": "unavailable", "message": "No browser for this test."}})
                )
            );
            workspace.read_with(cx, |w, cx| {
                assert!(w.browser_tabs(cx).is_empty());
                assert!(w.focused_pane().is_none());
                assert!(
                    w.closed.is_empty(),
                    "failed provisional tab must not enter reopen history"
                );
            });
        });
    }

    /// A workspace that had no tabs stays: the provisional tab's removal
    /// runs no last-tab rule, even one that closes emptied workspaces.
    #[gpui::test]
    fn open_external_failure_keeps_a_workspace_that_had_no_tabs(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use gentle_core::workspaces::LastTabClose;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Err("No browser for this test.")));
        with_manual_workspace(test, |workspace, _, cx| {
            workspace.update_in(cx, |w, _, cx| {
                cx.set_global(super::super::last_tab::Choice(LastTabClose::CloseWorkspace));
                let root = w.space().root.clone();
                w.push_space(Some("Other".into()), root);
                assert_eq!(w.current, 0);
                assert!(w.space().tabs.is_empty());
            });
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(json!({"op": "open", "external": true}), reply, window, cx)
            });
            cx.run_until_parked();
            assert_eq!(answer.try_recv().unwrap()["error"]["kind"], "unavailable");
            workspace.read_with(cx, |w, _| {
                assert_eq!(w.spaces.len(), 2, "the empty workspace stays");
                assert_eq!(w.spaces[0].name, "Pages");
                assert!(w.spaces[0].tabs.is_empty());
                assert!(w.closed.is_empty());
            });
        });
    }

    /// A failed launch in a named tab leaves its driven state as it was.
    #[gpui::test]
    fn open_external_failure_in_a_named_tab_keeps_it_undriven(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Err("No browser for this test.")));
        with_manual_workspace(test, |workspace, _, cx| {
            workspace.update_in(cx, |w, window, cx| w.open_browser_tab(window, cx));
            let pane = workspace.read_with(cx, |w, _| w.focused_pane().unwrap());
            let name = BrowserView::tab_name(pane);
            let old = "https://example.invalid/old";
            workspace.update_in(cx, |w, _, cx| {
                let panel = w.browser_view(pane).unwrap().read(cx).panel().clone();
                panel.update(cx, |panel, cx| panel.navigate(old.into(), None, cx));
            });
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(
                    json!({"op": "open", "name": name, "external": true}),
                    reply,
                    window,
                    cx,
                );
                let panel = w.browser_view(pane).unwrap().read(cx).panel().clone();
                assert!(!panel.read(cx).is_driven(), "not driven before the attach");
            });
            cx.run_until_parked();
            assert_eq!(answer.try_recv().unwrap()["error"]["kind"], "unavailable");
            workspace.read_with(cx, |w, cx| {
                let view = w.browser_view(pane).expect("a named tab is never closed");
                assert!(!view.read(cx).panel().read(cx).is_driven());
                assert_eq!(view.read(cx).panel().read(cx).url(), old);
            });
        });
    }

    #[gpui::test]
    fn failed_external_open_preserves_the_previous_tab(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Err("No browser for this test.")));
        with_manual_workspace(test, |workspace, _, cx| {
            let previous = workspace.update_in(cx, |w, window, cx| {
                for _ in 0..3 {
                    w.open_browser_tab(window, cx);
                }
                let previous = w.space().tabs[2].id;
                w.activate(0, window, cx);
                assert_eq!(w.space().previous, Some(previous));
                previous
            });
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(json!({"op": "open", "external": true}), reply, window, cx);
            });
            BrowserView::set_test_launch(None);
            cx.run_until_parked();
            assert_eq!(
                answer.try_recv().unwrap(),
                json!({"error": {"kind": "unavailable", "message": "No browser for this test."}})
            );
            workspace.update_in(cx, |w, window, cx| {
                assert_eq!(w.space().tabs.len(), 3);
                w.close_tab_now(0, window, cx);
                assert_eq!(w.tab().unwrap().id, previous);
            });
        });
    }

    /// `hidden` keeps the tab the user was on in front, as ordinary open
    /// keeps a hidden page out of sight.
    #[gpui::test]
    fn open_external_hidden_keeps_the_current_tab_in_front(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Ok(())));
        with_manual_workspace(test, |workspace, _, cx| {
            workspace.update_in(cx, |w, window, cx| w.open_browser_tab(window, cx));
            let before = workspace.read_with(cx, |w, _| w.focused_pane().unwrap());
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |w, window, cx| {
                w.browser_request(
                    json!({"op": "open", "external": true, "show": false}),
                    reply,
                    window,
                    cx,
                )
            });
            cx.run_until_parked();
            let tab = answer.try_recv().unwrap()["ok"]["tab"].clone();
            workspace.read_with(cx, |w, cx| {
                assert_eq!(w.focused_pane(), Some(before));
                let tabs = w.browser_tabs(cx);
                assert_eq!(tabs.len(), 2);
                let opened = tabs.iter().find(|entry| entry["tab"] == tab).unwrap();
                assert_eq!(opened["shown"], false);
            });
        });
    }

    /// A card an agent already named `tab-N` keeps that name; the external
    /// open answers a name the following ops resolve to its own tab.
    #[gpui::test]
    fn open_external_answers_a_name_no_card_shadows(test: &mut TestAppContext) {
        use crate::features::browser::BrowserView;
        use serde_json::json;
        BrowserView::set_test_launch(Some(Ok(())));
        with_manual_workspace(test, |workspace, _, cx| {
            let card = workspace.update_in(cx, |w, window, cx| {
                w.open_blank_card(window, cx);
                let card = w.stages[0].panel.clone();
                let name = BrowserView::tab_name(w.next_id + 1);
                card.update(cx, |p, cx| p.set_name(Some(name), cx));
                card
            });
            let request = |op, cx: &mut gpui_kit::VisualTestContext| {
                let (reply, answer) = std::sync::mpsc::channel();
                workspace.update_in(cx, |w, window, cx| w.browser_request(op, reply, window, cx));
                cx.run_until_parked();
                answer.try_recv().unwrap()
            };
            let answer = request(json!({"op": "open", "external": true}), cx);
            let tab = answer["ok"]["tab"].as_str().unwrap().to_string();
            let pane = workspace.read_with(cx, |w, _| w.focused_pane().unwrap());
            assert_eq!(tab, BrowserView::tab_name(pane));
            assert_ne!(
                card.read_with(cx, |p, _| p.name().map(str::to_string)),
                Some(tab.clone())
            );
            let panel = workspace.read_with(cx, |w, cx| {
                w.browser_view(pane).unwrap().read(cx).panel().clone()
            });
            assert!(panel.read_with(cx, |p, _| p.is_driven()));
            assert_eq!(
                request(json!({"op": "release", "tab": tab}), cx),
                json!({"ok": {"released": tab}})
            );
            assert!(
                !panel.read_with(cx, |p, _| p.is_driven()),
                "release reached the tab"
            );
        });
    }

    #[gpui::test]
    fn open_external_rejects_a_profile_or_a_name_that_is_no_browser_tab(cx: &mut TestAppContext) {
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            let mut request = |op, cx: &mut App| {
                let (reply, answer) = std::sync::mpsc::channel();
                workspace.update(cx, |w, cx| w.browser_request(op, reply, window, cx));
                answer.try_recv().expect("rejected at once")
            };
            assert_eq!(
                request(
                    json!({"op": "open", "external": true, "profile": "shared"}),
                    cx
                ),
                json!({"error": {
                    "kind": "unsupported",
                    "message": "The external manual browser uses its own profile; omit profile from open."
                }})
            );
            assert_eq!(
                request(json!({"op": "open", "external": true, "name": "slack"}), cx),
                json!({"error": {
                    "kind": "bad_op",
                    "message": "external opens in a new browser tab or a tab-<pane id> from tabs; omit name or use one"
                }})
            );
            let w = workspace.read(cx);
            assert!(w.browser_tabs(cx).is_empty());
            assert!(w.stages.is_empty());
        });
    }

    /// A card an agent named `tab-N` before browser tab N opened keeps that
    /// name: card names win, as before browser tabs existed.
    #[gpui::test]
    fn a_card_keeps_its_name_when_a_browser_tab_opens(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                w.open_blank_card(window, cx);
                let card = w.stages[0].panel.clone();
                let name = format!("tab-{}", w.next_id + 1);
                card.update(cx, |p, cx| p.set_name(Some(name.clone()), cx));
                w.open_browser_tab(window, cx);
                assert_eq!(
                    w.focused_pane()
                        .map(crate::features::browser::BrowserView::tab_name),
                    Some(name.clone())
                );
                let found = w.find_stage(&name, cx).unwrap().1;
                assert_eq!(found.entity_id(), card.entity_id());
            });
        });
    }

    #[gpui::test]
    fn browser_tab_keeps_its_agent_session_on_restore(cx: &mut TestAppContext) {
        use crate::features::workspace::{PaneTree, SavedPane, SavedTab, Tab, TabState};
        use serde_json::json;

        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            // Only the existence of the session path matters here; this test
            // never opens the chat or reads the path as a session file.
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
            let pane: SavedPane = serde_json::from_value(json!({
                "kind": "browser",
                "cwd": std::env::temp_dir(),
                "browser": {"url": "about:blank", "profile": "agent"},
                "session": path,
            }))
            .unwrap();
            workspace.update(cx, |w, cx| {
                let id = w.alloc_id();
                w.space_mut().tabs.push(Tab {
                    id,
                    pinned: false,
                    state: TabState::Unbuilt(SavedTab {
                        layout: PaneTree::Leaf(pane.clone()),
                        focused: 0,
                        pinned: false,
                    }),
                });
                w.activate(0, window, cx);
            });
            let snapshot = |cx: &App| workspace.read(cx).snapshot(cx).workspaces[0].tabs.clone();
            assert_eq!(snapshot(cx)[0].layout, PaneTree::Leaf(pane.clone()));
            let before = workspace.read(cx).focused_pane().unwrap();
            workspace.update(cx, |w, cx| w.close_tab(0, window, cx));
            workspace.update(cx, |w, cx| w.reopen_closed(window, cx));
            assert_ne!(workspace.read(cx).focused_pane(), Some(before));
            assert_eq!(snapshot(cx)[0].layout, PaneTree::Leaf(pane));
        });
    }

    /// New browser card: every call opens another empty page, shown at once.
    #[gpui::test]
    fn new_browser_card_opens_an_empty_page_each_time(cx: &mut TestAppContext) {
        use serde_json::json;
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |w, cx| w.open_blank_card(window, cx));
            workspace.update(cx, |w, cx| w.open_blank_card(window, cx));
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update(cx, |w, cx| {
                w.browser_request(json!({"op": "tabs"}), reply, window, cx)
            });
            let blank = |tab: &str| {
                json!({"tab": tab, "url": "about:blank", "title": "about:blank",
                       "shown": true, "driven": false, "profile": "shared"})
            };
            assert_eq!(
                answer.try_recv().expect("tabs answers synchronously"),
                json!({"ok": {"tabs": [blank("1"), blank("2")]}})
            );
        });
    }

    /// What the agent in the bug report did: the design tool opened the
    /// canvas, then it ran `gentle-open` on its URL twice and `gentle-browser
    /// open --name gentle-design` on it. One card, the design one, which the
    /// agent now drives; nothing went outside the app.
    #[gpui::test]
    fn one_card_per_page_whoever_opens_it(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            canvas_opened(workspace, window, cx);
            gentle_open(workspace, CANVAS, window, cx);
            gentle_open(workspace, CANVAS.trim_end_matches('/'), window, cx);
            browser_open(workspace, window, cx);
            let workspace = workspace.read(cx);
            assert_eq!(workspace.stages.len(), 1);
            let panel = workspace.stages[0].panel.read(cx);
            assert!(panel.is_design());
            assert!(panel.is_driven());
            assert_eq!(panel.name(), Some("gentle-design"));
            assert!(workspace.opened_outside.is_empty());
        });
    }

    /// The other order: `gentle-open` first, then the canvas notice. The
    /// card becomes the design card instead of getting a twin.
    #[gpui::test]
    fn the_canvas_takes_the_card_already_on_its_page(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            gentle_open(workspace, CANVAS, window, cx);
            canvas_opened(workspace, window, cx);
            gentle_open(workspace, "http://localhost:3000/", window, cx);
            let workspace = workspace.read(cx);
            assert_eq!(workspace.stages.len(), 2);
            assert!(workspace.stages[0].panel.read(cx).is_design());
            assert!(!workspace.stages[1].panel.read(cx).is_design());
            assert!(workspace.opened_outside.is_empty());
        });
    }

    /// Inside the app a new open of the URL already shown leaves the card
    /// as it is: no second card, nothing outside.
    #[gpui::test]
    fn a_reopen_keeps_the_card_inside_the_app(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, window, cx| {
            canvas_opened(workspace, window, cx);
            let reopen = CanvasNotice::Reopen { url: CANVAS.into() };
            workspace.update(cx, |w, cx| w.show_design_canvas(reopen, 1, window, cx));
            let workspace = workspace.read(cx);
            assert_eq!(workspace.stages.len(), 1);
            assert!(workspace.opened_outside.is_empty());
        });
    }

    /// "In my browser": the open, the closed tab's open again, a refresh and
    /// the two reports of one open, as `show_design_canvas` decides them
    /// before starting the browser.
    #[test]
    fn the_canvas_opens_outside_on_every_new_open_only() {
        let mut outside = gentle_core::web_browsers::OutsideCanvas::default();
        let start = std::time::Instant::now();
        let mut opens = |canvas: CanvasNotice, after: std::time::Duration| {
            super::opens_outside(&canvas) && outside.opens(CANVAS, start + after)
        };
        let open = || CanvasNotice::Open {
            url: CANVAS.into(),
            refreshed: false,
        };
        let second = std::time::Duration::from_secs(1);
        assert!(opens(open(), std::time::Duration::ZERO));
        // The `notify` text and the result of that same open.
        assert!(!opens(open(), second / 10));
        // A refresh reloads the tab that shows it.
        let refresh = CanvasNotice::Open {
            url: CANVAS.into(),
            refreshed: true,
        };
        assert!(!opens(refresh, second * 10));
        // The tab was closed (no page connected): the next open reopens it.
        let reopen = || CanvasNotice::Reopen { url: CANVAS.into() };
        assert!(opens(reopen(), second * 20));
        assert!(opens(open(), second * 30));
        assert!(!opens(CanvasNotice::Stopped, second * 40));
    }
}
