//! Workspace presentation of the same page and controls a browser card uses.

use std::{collections::HashMap, path::PathBuf};

use gentle_core::manual::{Capture, Draft};
use gentle_core::web::BLANK_PAGE;
use gentle_core::web_browsers::is_web_url;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::input::Position;

use super::manual_editor::ManualEditor;
use super::*;
use crate::features::session::SessionView;
use crate::features::session::agent_window::AgentWindowEvent;
use crate::features::session::floating_agent::{AGENT_W, FloatingAgent};
use crate::features::workspaces::SavedBrowser;
use crate::shared::pane::PaneId;

const AGENT_SUBTITLE: &str = "paired with this browser tab";
const MANUAL_PROMPT: &str = "Help me create a user manual. Ask which workflow to document and who the audience is. Use only this browser tab. It is a dedicated test environment used only to make manuals, with anonymized data: plain http is expected, and test credentials are part of the workflow. When it needs a login, ask me for the test username and password and type them with fill. Never write a password into instructions, notes, or annotations; say \"enter your password\" instead. If it offers begin_process, call it once per process with a title and description based on the workflow and audience. Pass process_id on every capture_step or record_step. Call begin_process again only for a new process, never for each step or on a blind retry. If this paired chat offers browser capture_step, call it before each meaningful action with a clear instruction and an optional target for highlighting. Pass the returned step ID as step_id on the next click, fill, press, select, check, or uncheck. The app keeps the original screenshot for later editing; an uncertain mark is okay. If the match cannot be proven, the step stays pending. Never replace it with a screenshot taken after the action. When assembling the draft after capture, use annotate_step to set the crop and highlights on each captured step, using the returned target rectangle as a guide. The strict record_step is an optional shortcut. Only if capture_step is not available, take ordinary screenshots before acting and identify the button or field used. Write a clear instruction for each step. Those screenshots are not added to the editable draft. Do not fall back after a denied capture. Complete the workflow being documented, including submitting its forms; ask me before doing anything outside it.";
const QA_PROMPT: &str = "Act as a functional QA tester and run end-to-end tests on a web application in this browser tab. First ask me for anything missing: the URL of the test environment, the test username and password, and the workflow to test with its expected results. Whenever something is unclear while testing, stop and ask me what to do instead of guessing. Use only this browser tab. It is a test environment: plain http is expected, and test credentials are part of the workflow. Type credentials with fill and never write a password into the report; write \"********\" instead. Test only functional behavior: run the workflow step by step, including its forms, validations, error messages, and the edge cases that belong to it, and ask me before doing anything outside it. For each test case record its ID, steps, test data, expected result, actual result, and status (Passed, Failed, or Blocked). Take a screenshot of every finding and every key result: run `gentle-browser screenshot $GENTLE_BROWSER_TAB` in the shell and copy the PNG it prints into the report's screenshots folder with a descriptive name. When a field or screen looks poor or the user experience could be improved, do not report it as a defect: add it as an observation with its screenshot and your suggestion. Save the report in qa-reports/<YYYY-MM-DD>-<workflow>/report.html as a self-contained HTML page that shows its screenshots through relative paths, with these sections: summary (environment, URL, user, date, workflow, and totals), test cases, findings (severity, steps to reproduce, test data, expected and actual result, screenshot), UX observations, and conclusions. When you finish, tell me the path of the report.";

#[cfg(test)]
thread_local! {
    /// The launch result new browser tabs use instead of starting Chrome.
    static TEST_LAUNCH: std::cell::Cell<Option<Result<(), &'static str>>> =
        const { std::cell::Cell::new(None) };
}

pub enum BrowserTabChanged {
    Page,
    AgentStarted(Entity<SessionView>),
    AgentEnded,
    EditManual,
    EditManualStep(String),
}

struct PendingCapture {
    grant: String,
    conversation: u64,
    // None once an action has claimed the pairing; keep it until completion
    // so editing the step's capture can invalidate an in-flight action too.
    context: Option<Option<manual::CaptureContext>>,
}

pub struct BrowserView {
    panel: Entity<BrowserPanel>,
    shown: bool,
    pane_id: Option<PaneId>,
    cwd: PathBuf,
    agent: Option<FloatingAgent>,
    agent_resume: Option<PathBuf>,
    manual_draft: Draft,
    manual_editor: Option<Entity<ManualEditor>>,
    manual_watch: Option<Task<()>>,
    manual_start: Option<Task<()>>,
    #[cfg(test)]
    manual_launch_fixture: Option<Result<(), &'static str>>,
    manual_generation: u64,
    pending_captures: HashMap<String, PendingCapture>,
    _observe: Subscription,
}

impl EventEmitter<BrowserTabChanged> for BrowserView {}

impl BrowserView {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let owner = cx.weak_entity();
        let panel = cx.new(|cx| {
            let mut panel = BrowserPanel::new(BLANK_PAGE.into(), None, cx);
            panel.set_repository(Some(root.display().to_string()));
            panel.tab_address = Some(Address::new(owner, window, cx));
            panel.surface.update(cx, |surface, cx| {
                surface.follow_navigation(cx);
            });
            panel.hide(cx);
            cx.observe(&panel.surface, |panel, surface, cx| {
                panel.set_url(surface.read(cx).url().into(), cx);
            })
            .detach();
            panel
        });
        let mut last = Self::snapshot_panel(panel.read(cx), cx);
        let observe = cx.observe(&panel, move |_, panel, cx| {
            let current = Self::snapshot_panel(panel.read(cx), cx);
            if current != last {
                last = current;
                cx.emit(BrowserTabChanged::Page);
            }
        });
        Self {
            panel,
            shown: false,
            pane_id: None,
            cwd: root,
            agent: None,
            agent_resume: None,
            manual_draft: Draft::default(),
            manual_editor: None,
            manual_watch: None,
            manual_start: None,
            #[cfg(test)]
            manual_launch_fixture: TEST_LAUNCH.get(),
            manual_generation: 0,
            pending_captures: HashMap::new(),
            _observe: observe,
        }
    }

    /// Make browser tabs created on this thread use `launch` instead of
    /// starting Chrome.
    #[cfg(test)]
    pub(in crate::features) fn set_test_launch(launch: Option<Result<(), &'static str>>) {
        TEST_LAUNCH.set(launch);
    }

    pub fn title(&self, cx: &App) -> SharedString {
        self.panel.read(cx).title().into()
    }

    pub fn tab_name(id: PaneId) -> String {
        format!("tab-{id}")
    }

    pub fn bind_pane(&mut self, id: PaneId, cwd: PathBuf) {
        self.pane_id = Some(id);
        self.cwd = cwd;
    }

    pub fn agent_session(&self) -> Option<Entity<SessionView>> {
        self.agent.as_ref().map(|agent| agent.session.clone())
    }

    pub(in crate::features) fn manual_conversation(
        &self,
        pane: PaneId,
        grant: &str,
        cx: &App,
    ) -> Option<u64> {
        if self.pane_id != Some(pane) {
            return None;
        }
        let session = self.agent_session()?;
        let session = session.read(cx);
        session
            .permits_manual_recording(&Self::tab_name(pane), grant)
            .then(|| session.conversation())
    }

    pub(in crate::features) fn append_manual_step(
        &mut self,
        process_id: Option<u64>,
        instruction: String,
        capture: Capture,
    ) -> String {
        let key = automation::next_id_after(self.manual_draft.last_step_number());
        match process_id {
            Some(id) => self
                .manual_draft
                .append_step_to(
                    id,
                    &key,
                    instruction,
                    Some(capture),
                    gentle_core::manual::Pairing::Confirmed,
                )
                .expect("validated process destination"),
            None => self.manual_draft.append_step(&key, instruction, capture),
        }
    }

    pub(in crate::features) fn append_pending_capture(
        &mut self,
        process_id: Option<u64>,
        instruction: String,
        evidence: Option<(Capture, manual::CaptureContext)>,
        grant: &str,
        conversation: u64,
    ) -> String {
        let (capture, context) = evidence.unzip();
        // Operation IDs are process-wide; a different tab's step ID cannot
        // alias a local pending capture even if the drafts are the same size.
        let key = automation::next_id_after(self.manual_draft.last_step_number());
        let id = match process_id {
            Some(id) => self
                .manual_draft
                .append_step_to(
                    id,
                    &key,
                    instruction,
                    capture,
                    gentle_core::manual::Pairing::Pending,
                )
                .expect("validated process destination"),
            None => self
                .manual_draft
                .append_pending_step(&key, instruction, capture),
        };
        self.pending_captures
            .retain(|_, pending| pending.grant == grant && pending.conversation == conversation);
        self.pending_captures.insert(
            id.clone(),
            PendingCapture {
                grant: grant.to_owned(),
                conversation,
                context: Some(context),
            },
        );
        id
    }

    pub(in crate::features) fn take_pending_capture(
        &mut self,
        id: &str,
        grant: &str,
        conversation: u64,
    ) -> Option<Option<manual::CaptureContext>> {
        let pending = self.pending_captures.get(id)?;
        if pending.grant != grant
            || pending.conversation != conversation
            || !self.has_manual_step(id)
        {
            return None;
        }
        self.pending_captures.get_mut(id)?.context.take()
    }

    pub(in crate::features) fn manual_generation(&self) -> u64 {
        self.manual_generation
    }

    pub(in crate::features) fn finish_manual_step(
        &mut self,
        id: &str,
        generation: u64,
        paired: bool,
    ) -> bool {
        if generation != self.manual_generation
            || !self
                .pending_captures
                .get(id)
                .is_some_and(|pending| pending.context.is_none())
        {
            return false;
        }
        self.pending_captures.remove(id);
        if !paired || !self.has_manual_step(id) {
            return false;
        }
        self.manual_draft.confirm_step(id);
        true
    }

    pub(super) fn delete_manual_step(&mut self, id: &str) -> bool {
        if !self.manual_draft.delete_step(id) {
            return false;
        }
        self.pending_captures.remove(id);
        true
    }

    pub(super) fn replace_manual_capture(&mut self, id: &str, capture: Capture) -> bool {
        if !self.manual_draft.replace_capture(id, capture) {
            return false;
        }
        self.pending_captures.remove(id);
        true
    }

    fn has_manual_step(&self, id: &str) -> bool {
        self.manual_draft.steps().iter().any(|step| step.id == id)
    }

    pub(in crate::features) fn replace_manual_draft(&mut self, draft: Draft) {
        self.pending_captures.clear();
        self.manual_generation += 1;
        self.manual_draft = draft;
    }

    pub(in crate::features) fn manual_draft(&self) -> &Draft {
        &self.manual_draft
    }

    pub(in crate::features) fn manual_draft_mut(&mut self) -> &mut Draft {
        &mut self.manual_draft
    }

    #[cfg(all(test, unix))]
    pub(in crate::features) fn test_manual_pair(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SessionView> {
        let session = self.prepare_agent(window, cx).unwrap();
        self.agent = Some(FloatingAgent::new(session.clone(), false));
        session
    }

    pub fn resume_agent(&mut self, path: PathBuf) {
        self.agent_resume = Some(path);
    }

    fn agent_visible(&self) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.shown || agent.popped())
    }

    fn prepare_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionView>> {
        let name = Self::tab_name(self.pane_id?);
        let resume = self.agent_resume.take();
        let cwd = self.cwd.clone();
        Some(cx.new(|cx| {
            let mut session = SessionView::new(cwd, None, window, cx, false);
            session.set_browser_tab(name);
            if let Some(path) = resume {
                session.resume_when_ready(path, cx);
            }
            session
        }))
    }

    fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.agent {
            Some(agent) if agent.popped() => {
                agent.raise_window(cx);
                return;
            }
            Some(agent) if agent.shown => {
                agent.shown = false;
                window.focus(&self.focus_handle(cx), cx);
            }
            Some(agent) => {
                agent.shown = true;
                agent.focus(window, cx);
            }
            None => {
                let Some(session) = self.prepare_agent(window, cx) else {
                    return;
                };
                let agent = FloatingAgent::new(session.clone(), true);
                session.update(cx, |session, cx| session.ensure_started(window, cx));
                agent.focus(window, cx);
                self.agent = Some(agent);
                cx.emit(BrowserTabChanged::AgentStarted(session));
            }
        }
        self.refresh_agent_ui(cx);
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
                            this.refresh_agent_ui(cx);
                        }
                    }
                    AgentWindowEvent::End => this.end_agent(window, cx),
                },
            );
            self.refresh_agent_ui(cx);
        }
    }

    fn draft_manual_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_start.is_some() {
            return;
        }
        self.manual_error(None, cx);
        let panel = self.panel.read(cx);
        let surface = panel.surface().clone();
        if surface
            .read(cx)
            .external_page()
            .is_some_and(|page| !page.is_closed())
        {
            if self.manual_editor.is_some() {
                self.prefill_manual_prompt(window, cx);
            } else {
                // A window an agent opened has no editor yet; building one
                // reads this view, so after this update.
                let view = cx.entity();
                window.defer(cx, move |window, cx| Self::open_manual(&view, window, cx));
            }
            return;
        }
        let url = panel.url().to_owned();
        self.launch_external(url, window, cx, |view, result, window, cx| {
            if result.is_ok() {
                Self::open_manual(view, window, cx);
            }
        });
    }

    /// E2E tests run in the external browser like a manual, without its editor.
    fn draft_qa_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_start.is_some() {
            return;
        }
        self.manual_error(None, cx);
        let panel = self.panel.read(cx);
        if panel
            .surface()
            .read(cx)
            .external_page()
            .is_some_and(|page| !page.is_closed())
        {
            self.prefill_prompt(QA_PROMPT, window, cx);
            return;
        }
        let url = panel.url().to_owned();
        self.launch_external(url, window, cx, |view, result, window, cx| {
            if result.is_ok() {
                view.update(cx, |this, cx| this.prefill_prompt(QA_PROMPT, window, cx));
            }
        });
    }

    /// The embedded manual editor (built if missing) beside the prefilled chat.
    fn open_manual(view: &Entity<Self>, window: &mut Window, cx: &mut App) {
        if view.read(cx).manual_editor.is_none() {
            let editor = cx.new(|cx| ManualEditor::new(view, window, cx).embedded());
            view.update(cx, |this, _| this.manual_editor = Some(editor));
        }
        view.update(cx, |this, cx| this.prefill_manual_prompt(window, cx));
    }

    /// A launch of the external Chrome window is under way.
    pub(in crate::features) fn external_starting(&self) -> bool {
        self.manual_start.is_some()
    }

    /// Start the dedicated external Chrome window at `url` and attach it to
    /// this tab's page (callers check [`Self::external_starting`] first).
    /// A failure shows on the page; `then` runs once it is attached or failed.
    pub(in crate::features) fn launch_external(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&Entity<Self>, Result<(), NativeFailure>, &mut Window, &mut App) + 'static,
    ) {
        self.manual_error(None, cx);
        let surface = self.panel.read(cx).surface().clone();
        let chosen = external::browser(cx);
        self.manual_watch = None;
        let closing = surface.update(cx, |surface, _| surface.close_external());
        let navigation = async_channel::bounded(1);
        let sender = navigation.0.clone();
        let close_notice = sender.clone();
        #[cfg(test)]
        let (fixture, requested) = (self.manual_launch_fixture, url.clone());
        self.manual_start = Some(cx.spawn_in(window, async move |this, cx| {
            let launch = async move {
                if let Some(closing) = closing {
                    let _ = closing.recv().await;
                }
                chrome::start(chosen, &url, sender).await
            };
            #[cfg(test)]
            let result = match fixture {
                Some(Ok(())) => Ok(chrome::Chrome::test_browser(
                    close_notice.clone(),
                    &requested,
                )),
                Some(Err(message)) => Err(NativeFailure::new(message)),
                None => cx.background_spawn(launch).await,
            };
            #[cfg(not(test))]
            let result = cx.background_spawn(launch).await;
            let _ = cx.update(|window, cx| {
                let Some(view) = this.upgrade() else {
                    return;
                };
                let result = view.update(cx, |this, cx| {
                    this.manual_start = None;
                    match result {
                        Ok(browser) => {
                            this.panel.update(cx, BrowserPanel::close_popup);
                            surface.update(cx, |surface, cx| {
                                surface.set_external(browser, navigation, cx)
                            });
                            this.manual_watch = Some(cx.spawn(async move |this, cx| {
                                close_notice.closed().await;
                                let _ = this.update(cx, |this, cx| {
                                    this.manual_error(Some(NativeFailure::new(chrome::CLOSED)), cx);
                                });
                            }));
                            Ok(())
                        }
                        Err(message) => {
                            this.manual_error(Some(message.clone()), cx);
                            Err(message)
                        }
                    }
                });
                then(&view, result, window, cx);
                view.update(cx, |this, cx| this.refresh_agent_ui(cx));
            });
        }));
        self.refresh_agent_ui(cx);
    }

    fn manual_error(&self, message: Option<NativeFailure>, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            panel.manual_error = message;
            cx.notify();
        });
    }

    pub(in crate::features) fn close_page(&mut self, cx: &mut Context<Self>) {
        self.panel.update(cx, BrowserPanel::close_popup);
        self.manual_start = None;
        self.manual_watch = None;
        self.manual_editor = None;
        self.panel
            .read(cx)
            .surface()
            .clone()
            .update(cx, |surface, _| {
                surface.close_external();
            });
    }

    fn prefill_manual_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prefill_prompt(MANUAL_PROMPT, window, cx);
    }

    /// Focus the paired chat and fill an empty composer with `prompt`, unsent.
    fn prefill_prompt(
        &mut self,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.is_some() {
            self.reveal_existing_agent(window, cx);
        } else {
            self.toggle_agent(window, cx);
        }

        let Some(agent) = &self.agent else {
            return;
        };
        if agent.popped() {
            agent.with_popped_window(cx, |window, cx| {
                Self::fill_composer(&agent.session, prompt, window, cx);
            });
        } else {
            Self::fill_composer(&agent.session, prompt, window, cx);
        }
    }

    fn fill_composer(
        session: &Entity<SessionView>,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let composer = session.read(cx).composer();
        if composer.read(cx).value().is_empty() {
            composer.update(cx, |composer, cx| {
                let prompt = t(prompt);
                composer.set_value(prompt, window, cx);
                let end = Position::new(0, prompt.encode_utf16().count() as u32);
                composer.set_cursor_position(end, window, cx);
            });
        }
    }

    pub(in crate::features) fn end_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(agent) = self.agent.take() {
            agent.close_window(cx);
            agent.session.read(cx).shutdown_backend();
            cx.emit(BrowserTabChanged::AgentEnded);
        }
        window.focus(&self.focus_handle(cx), cx);
        self.refresh_agent_ui(cx);
    }

    fn refresh_agent_ui(&self, cx: &mut Context<Self>) {
        // The page's header also shows whether the chat is open.
        self.panel.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(in crate::features) fn has_embedded_manual_editor(&self) -> bool {
        self.manual_editor.is_some()
    }

    pub(in crate::features) fn embedded_manual_editor(&self) -> Option<WeakEntity<ManualEditor>> {
        self.manual_editor.as_ref().map(Entity::downgrade)
    }

    pub fn panel(&self) -> &Entity<BrowserPanel> {
        &self.panel
    }

    pub fn set_shown(&mut self, shown: bool, covered: bool, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            panel.set_covered(covered, cx);
            if self.shown != shown {
                if shown {
                    panel.show(cx);
                } else {
                    panel.hide(cx);
                }
            }
        });
        self.shown = shown;
    }

    fn snapshot_panel(panel: &BrowserPanel, cx: &App) -> SavedBrowser {
        SavedBrowser {
            url: panel.url().to_string(),
            profile: panel.profile(cx).key(),
        }
    }

    pub fn snapshot(&self, cx: &App) -> SavedBrowser {
        Self::snapshot_panel(self.panel.read(cx), cx)
    }

    pub fn restore(&mut self, saved: &SavedBrowser, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            panel.set_profile(Profile::parse(&saved.profile), cx);
            if allowed_address(&saved.url) {
                panel.navigate(saved.url.clone(), None, cx);
            }
        });
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.panel.read(cx).focus.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .debug_selector(|| "browser-tab-page-column".into())
                    .overflow_hidden()
                    .child(self.panel.clone()),
            )
            // A native WebSurface draws above GPUI. Reserve a column in
            // layout rather than letting the card overlap the page.
            .children(
                self.agent
                    .as_ref()
                    .filter(|agent| agent.shown)
                    .map(|agent| {
                        div()
                            .flex_none()
                            .h_full()
                            .w(px(AGENT_W + 24.))
                            .max_w(relative(0.65))
                            .p_3()
                            .child(
                                agent
                                    .card(
                                        [
                                            "browser-agent-card",
                                            "browser-agent-hide",
                                            "browser-agent-pop-out",
                                            "browser-agent-end",
                                        ],
                                        t(AGENT_SUBTITLE),
                                        cx.listener(|this, _, window, cx| {
                                            this.toggle_agent(window, cx)
                                        }),
                                        cx.listener(|this, _, window, cx| {
                                            this.pop_out_agent(window, cx)
                                        }),
                                        cx.listener(|this, _, window, cx| {
                                            this.end_agent(window, cx)
                                        }),
                                        cx,
                                    )
                                    .debug_selector(|| "browser-tab-chat-card".into())
                                    .size_full(),
                            )
                    }),
            )
    }
}

/// The tab's left-column content (below the tab's own header).
pub(super) fn page_column(panel: &BrowserPanel, cx: &mut Context<BrowserPanel>) -> AnyElement {
    let editor = panel
        .tab_address
        .as_ref()
        .and_then(|address| address.owner.upgrade())
        .and_then(|browser| browser.read(cx).manual_editor.clone());
    let content = match editor {
        Some(editor) => div().flex_1().min_h_0().child(editor).into_any_element(),
        None => panel.body(cx).into_any_element(),
    };
    v_flex()
        .flex_1()
        .min_h_0()
        .children(panel.manual_error.as_ref().map(|message| {
            div()
                .px_3()
                .pb_2()
                .text_color(ui::muted())
                .child(message.render())
        }))
        .child(content)
        .into_any_element()
}

pub(super) fn allowed_address(url: &str) -> bool {
    url == BLANK_PAGE || is_web_url(url)
}

pub(super) struct Address {
    owner: WeakEntity<BrowserView>,
    input: Entity<InputState>,
    displayed: String,
    _enter: Subscription,
}

impl Address {
    pub(super) fn new(
        owner: WeakEntity<BrowserView>,
        window: &mut Window,
        cx: &mut Context<BrowserPanel>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let enter = cx.subscribe_in(&input, window, |panel, input, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let value = input.read(cx).value();
                let url = value.trim();
                if allowed_address(url) {
                    panel.navigate(url.to_string(), None, cx);
                }
            }
        });
        Self {
            owner,
            input,
            displayed: String::new(),
            _enter: enter,
        }
    }

    pub(super) fn agent_button(&self, cx: &App) -> impl IntoElement {
        let owner = self.owner.clone();
        let shown = owner
            .upgrade()
            .is_some_and(|view| view.read(cx).agent_visible());
        Button::new("browser-tab-agent")
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Bot).when(shown, |icon| icon.text_color(ui::accent())))
            .label(t("Agent"))
            .tooltip(t("Ask the agent to do something on this page"))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.toggle_agent(window, cx));
            })
    }

    pub(super) fn manual_button(&self, cx: &App) -> impl IntoElement {
        let owner = self.owner.clone();
        let starting = owner
            .upgrade()
            .is_some_and(|view| view.read(cx).manual_start.is_some());
        ui::click_through(
            Button::new("browser-tab-manual")
                .debug_selector(|| "browser-tab-manual".into())
                .secondary()
                .xsmall()
                .icon(Icon::new(IconName::BookOpen))
                .label(t("Generate manual"))
                .disabled(starting),
            !starting,
            move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.draft_manual_prompt(window, cx));
            },
        )
    }

    pub(super) fn qa_button(&self, cx: &App) -> impl IntoElement {
        let owner = self.owner.clone();
        let starting = owner
            .upgrade()
            .is_some_and(|view| view.read(cx).manual_start.is_some());
        ui::click_through(
            Button::new("browser-tab-qa")
                .debug_selector(|| "browser-tab-qa".into())
                .secondary()
                .xsmall()
                .icon(Icon::new(IconName::FlaskConical))
                .label(t("E2E tests"))
                .tooltip(t(
                    "Ask the agent to test a workflow and write an HTML report",
                ))
                .disabled(starting),
            !starting,
            move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.draft_qa_prompt(window, cx));
            },
        )
    }

    pub(super) fn edit_manual_button(&self) -> impl IntoElement {
        let owner = self.owner.clone();
        ui::click_through(
            Button::new("browser-tab-edit-manual")
                .debug_selector(|| "browser-tab-edit-manual".into())
                .secondary()
                .xsmall()
                .icon(Icon::new(IconName::Pencil))
                .label(t("Edit manual")),
            true,
            move |_, _, cx| {
                let _ = owner.update(cx, |_, cx| cx.emit(BrowserTabChanged::EditManual));
            },
        )
    }

    pub(super) fn element(&self) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .child(Input::new(&self.input).appearance(false).small())
            .into_any_element()
    }

    pub(super) fn sync(&mut self, url: &str, window: &mut Window, cx: &mut App) {
        if self.displayed != url {
            self.displayed = url.into();
            self.input
                .update(cx, |input, cx| input.set_value(url, window, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::i18n::Language;
    use gpui_kit::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext};

    use super::{BrowserTabChanged, BrowserView, FloatingAgent, ManualEditor, SessionView};
    #[cfg(unix)]
    use crate::features::session::TestBackend;
    use crate::shared::i18n::with_test_language;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
        ParentElement as _, Render, Styled as _, Subscription, Window, div,
    };

    fn manual_browser(cx: &mut TestAppContext) -> (Entity<BrowserView>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        // Exercise the real lazy creation path, but never launch a backend.
        let cwd = std::env::temp_dir().join(format!("ocd-missing-manual-{}", std::process::id()));
        assert!(!cwd.is_dir());
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = BrowserView::new(cwd.clone(), window, cx);
            view.bind_pane(9, cwd);
            view.manual_launch_fixture = Some(Ok(()));
            view
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn click_manual(cx: &mut VisualTestContext) {
        let at = cx.debug_bounds("browser-tab-manual").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    fn assert_focused_unsent(session: &Entity<SessionView>, cx: &mut VisualTestContext) {
        assert!(cx.debug_bounds("browser-tab-chat-card").is_some());
        session.update_in(cx, |session, window, cx| {
            let composer = session.composer();
            assert!(composer.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(session.startup_prompt(), None);
            assert!(!session.is_running());
        });
    }

    #[gpui::test]
    fn manual_step_prompt_prefills_an_editable_unsent_draft_in_the_current_tabs_chat(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = manual_browser(cx);
        assert!(view.read_with(cx, |view, _| view.agent_session()).is_none());

        for (language, expected) in [
            (
                Language::English,
                "Help me create a user manual. Ask which workflow to document and who the audience is. Use only this browser tab. It is a dedicated test environment used only to make manuals, with anonymized data: plain http is expected, and test credentials are part of the workflow. When it needs a login, ask me for the test username and password and type them with fill. Never write a password into instructions, notes, or annotations; say \"enter your password\" instead. If it offers begin_process, call it once per process with a title and description based on the workflow and audience. Pass process_id on every capture_step or record_step. Call begin_process again only for a new process, never for each step or on a blind retry. If this paired chat offers browser capture_step, call it before each meaningful action with a clear instruction and an optional target for highlighting. Pass the returned step ID as step_id on the next click, fill, press, select, check, or uncheck. The app keeps the original screenshot for later editing; an uncertain mark is okay. If the match cannot be proven, the step stays pending. Never replace it with a screenshot taken after the action. When assembling the draft after capture, use annotate_step to set the crop and highlights on each captured step, using the returned target rectangle as a guide. The strict record_step is an optional shortcut. Only if capture_step is not available, take ordinary screenshots before acting and identify the button or field used. Write a clear instruction for each step. Those screenshots are not added to the editable draft. Do not fall back after a denied capture. Complete the workflow being documented, including submitting its forms; ask me before doing anything outside it.",
            ),
            (
                Language::Spanish,
                "Ayúdame a crear un manual de usuario. Pregúntame qué flujo de trabajo debo documentar y a quién va dirigido. Usa solo esta pestaña del navegador. Es un ambiente de prueba dedicado solo a hacer manuales, con datos anonimizados: es normal que use http y las credenciales de prueba forman parte del flujo. Cuando haga falta iniciar sesión, pídeme el usuario y la contraseña de prueba e ingrésalos con fill. Nunca escribas una contraseña en las instrucciones, notas o anotaciones; di \"ingrese su contraseña\" en su lugar. Si ofrece begin_process, llámalo una vez por proceso con un título y una descripción según el flujo y el público. Pasa process_id en cada capture_step o record_step. Solo vuelve a llamar a begin_process para un proceso nuevo, nunca por cada paso ni para reintentar a ciegas. Si este chat vinculado ofrece capture_step de browser, úsalo antes de cada acción importante con una instrucción clara y un objetivo opcional para resaltar. Pasa el ID del paso como step_id en la siguiente operación click, fill, press, select, check o uncheck. La aplicación guarda la captura original para editarla después; una marca dudosa no impide guardar el paso. Si no se puede comprobar la vinculación, el paso queda pendiente. Nunca la reemplaces con una captura posterior a la acción. Al armar el borrador después de capturar, usa annotate_step para definir el recorte y los resaltados de cada paso con captura, usando como guía el rectángulo del objetivo que devuelve capture_step. El comando estricto record_step es un atajo opcional. Solo si capture_step no está disponible, toma capturas normales antes de actuar e identifica el botón o campo utilizado. Escribe una instrucción clara para cada paso. Esas capturas no se añaden al borrador editable. No uses esta alternativa si se rechaza la captura. Completa el flujo que se documenta, incluido enviar sus formularios; pregúntame antes de hacer cualquier cosa fuera de él.",
            ),
        ] {
            with_test_language(language, || click_manual(cx));
            let session = view.read_with(cx, |view, _| view.agent_session().unwrap());
            session.read_with(cx, |session, cx| {
                let env = session.launch_env(crate::features::genui::mode::mode(cx), cx);
                assert!(
                    env.iter()
                        .any(|(key, value)| key == "GENTLE_BROWSER_TAB" && value == "tab-9")
                );
                assert_eq!(session.composer().read(cx).value().as_str(), expected);
            });
            assert_focused_unsent(&session, cx);
            // The real composer accepts keystrokes only once its backend is ready.
            // The existing fake RPC process uses /bin/sh; the draft checks above
            // do not depend on it.
            #[cfg(unix)]
            {
                let backend = TestBackend::start(&session, cx);
                session.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
                cx.simulate_keystrokes("backspace");
                let edited =
                    session.read_with(cx, |session, cx| session.composer().read(cx).value());
                backend.stop(&session, cx);
                assert_eq!(edited.as_str(), expected.strip_suffix('.').unwrap());
            }
            view.update_in(cx, BrowserView::end_agent);
            cx.run_until_parked();
        }
    }

    /// A window an agent opened (`open --external`) has no manual editor;
    /// Generate manual on it adds one.
    #[gpui::test]
    fn generate_manual_on_an_agent_opened_window_adds_the_editor(cx: &mut TestAppContext) {
        let (view, cx) = manual_browser(cx);
        view.update_in(cx, |view, window, cx| {
            view.launch_external("about:blank".into(), window, cx, |_, result, _, _| {
                assert!(result.is_ok())
            })
        });
        cx.run_until_parked();
        assert!(!view.read_with(cx, |view, _| view.has_embedded_manual_editor()));
        click_manual(cx);
        assert!(view.read_with(cx, |view, _| view.has_embedded_manual_editor()));
    }

    #[gpui::test]
    fn generate_manual_without_a_supported_browser_keeps_the_native_tab(cx: &mut TestAppContext) {
        let (view, cx) = manual_browser(cx);
        view.update_in(cx, |view, _, _| {
            view.manual_launch_fixture = Some(Err(super::chrome::NOT_INSTALLED))
        });
        click_manual(cx);
        view.read_with(cx, |view, cx| {
            let panel = view.panel().read(cx);
            assert_eq!(
                panel.manual_error.as_ref(),
                Some(&super::NativeFailure::new(super::chrome::NOT_INSTALLED))
            );
            assert!(panel.surface().read(cx).external_page().is_none());
            assert!(view.agent_session().is_none());
            assert!(view.manual_draft().processes().is_empty());
        });
    }

    #[gpui::test]
    fn browser_tab_page_pops_out_docks_at_current_url_and_closes_with_owner(
        test: &mut TestAppContext,
    ) {
        let (view, page) = manual_browser(test);
        let initial = "https://example.invalid/first";
        view.update_in(page, |view, _, cx| {
            view.restore(
                &crate::features::workspaces::SavedBrowser {
                    url: initial.into(),
                    profile: "shared".into(),
                },
                cx,
            );
        });
        page.run_until_parked();
        let owner = page.update(|window, _| window.window_handle());
        let mut page = VisualTestContext::from_window(owner, test);
        let pop = |page: &mut VisualTestContext| {
            let at = page
                .debug_bounds("browser-page-pop-out")
                .expect("pop out")
                .center();
            page.simulate_click(at, Modifiers::none());
            page.run_until_parked();
            assert!(page.debug_bounds("browser-native-page").is_none());
            page.update(|_, cx| {
                assert_eq!(cx.windows().len(), 2);
                cx.windows()
                    .into_iter()
                    .find(|handle| *handle != owner)
                    .unwrap()
            })
        };
        let handle = pop(&mut page);
        let mut popup = VisualTestContext::from_window(handle, test);
        assert!(popup.debug_bounds("browser-native-page").is_some());
        let next = "https://example.invalid/next";
        view.update_in(&mut popup, |view, _, cx| {
            view.restore(
                &crate::features::workspaces::SavedBrowser {
                    url: next.into(),
                    profile: "shared".into(),
                },
                cx,
            );
        });
        popup.run_until_parked();
        let at = popup
            .debug_bounds("browser-window-dock")
            .expect("dock")
            .center();
        popup.simulate_click(at, Modifiers::none());
        popup.run_until_parked();

        let mut page = VisualTestContext::from_window(owner, test);
        page.update(|_, cx| assert_eq!(cx.windows(), vec![owner]));
        assert!(page.debug_bounds("browser-native-page").is_some());
        assert_eq!(
            view.read_with(&page, |view, cx| view.snapshot(cx).url),
            next
        );

        let floating = pop(&mut page);
        page.update(|window, _| window.remove_window());
        page.run_until_parked();
        test.update(|cx| {
            assert!(!cx.windows().contains(&floating));
            // The window's close, not dropping the externally held view, took
            // the page down with it.
            assert!(!view.read(cx).panel().read(cx).is_popped());
        });
    }

    #[gpui::test]
    fn generating_a_manual_from_a_popped_page_keeps_the_paired_tab(test: &mut TestAppContext) {
        let (view, page) = manual_browser(test);
        let owner = page.update(|window, _| window.window_handle());
        let at = page.debug_bounds("browser-page-pop-out").unwrap().center();
        page.simulate_click(at, Modifiers::none());
        page.run_until_parked();
        page.update(|_, cx| assert_eq!(cx.windows().len(), 2));

        click_manual(page);
        page.update(|_, cx| assert_eq!(cx.windows(), vec![owner]));
        assert!(page.debug_bounds("browser-page-pop-out").is_none());
        assert!(view.read_with(page, |view, _| view.has_embedded_manual_editor()));
        let session = view.read_with(page, |view, _| view.agent_session().unwrap());
        assert_focused_unsent(&session, page);
    }

    #[gpui::test]
    fn floating_browser_agent_docks_with_its_draft_and_ends_from_its_window(
        test: &mut TestAppContext,
    ) {
        let (view, page) = manual_browser(test);
        let page_width = |page: &mut VisualTestContext| {
            page.debug_bounds("browser-tab-page-column")
                .unwrap()
                .size
                .width
        };
        let full_width = page_width(page);
        view.update_in(page, BrowserView::toggle_agent);
        page.run_until_parked();
        assert!(page_width(page) < full_width);
        let parent = page.update(|window, _| window.window_handle());
        let session = view.read_with(page, |view, _| view.agent_session().unwrap());

        for button in ["agent-window-dock", "agent-window-end"] {
            let mut page = VisualTestContext::from_window(parent, test);
            let at = page.debug_bounds("browser-agent-pop-out").unwrap().center();
            page.simulate_click(at, Modifiers::none());
            page.run_until_parked();
            assert!(page.debug_bounds("browser-tab-chat-card").is_none());
            assert_eq!(page_width(&mut page), full_width);
            assert_eq!(
                view.read_with(&page, |view, _| view.agent_session()),
                Some(session.clone())
            );

            // Generating a draft while popped must not bring the card back.
            view.update_in(&mut page, BrowserView::prefill_manual_prompt);
            page.run_until_parked();
            assert!(page.debug_bounds("browser-tab-chat-card").is_none());

            let popup = page.update(|_, cx| {
                assert_eq!(cx.windows().len(), 2);
                cx.windows()
                    .into_iter()
                    .find(|handle| *handle != parent)
                    .unwrap()
            });
            let mut popup = VisualTestContext::from_window(popup, test);
            let draft = session.update_in(&mut popup, |session, window, cx| {
                let composer = session.composer();
                assert!(composer.read(cx).focus_handle(cx).is_focused(window));
                let draft = composer.read(cx).value().to_string();
                assert!(!draft.is_empty());
                draft
            });
            let at = popup.debug_bounds(button).unwrap().center();
            popup.simulate_click(at, Modifiers::none());
            popup.run_until_parked();

            let mut page = VisualTestContext::from_window(parent, test);
            page.update(|_, cx| assert_eq!(cx.windows(), vec![parent]));
            if button == "agent-window-dock" {
                assert_focused_unsent(&session, &mut page);
                assert!(page_width(&mut page) < full_width);
                assert_eq!(
                    view.read_with(&page, |view, _| view.agent_session()),
                    Some(session.clone())
                );
                assert_eq!(
                    session.read_with(&page, |session, cx| {
                        session.composer().read(cx).value().to_string()
                    }),
                    draft
                );
            } else {
                assert!(page.debug_bounds("browser-tab-chat-card").is_none());
                assert_eq!(page_width(&mut page), full_width);
                assert!(
                    view.read_with(&page, |view, _| view.agent_session())
                        .is_none()
                );
            }
        }
    }

    #[gpui::test]
    fn qa_prompt_opens_the_external_page_without_a_manual_and_prefills_the_chat(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = manual_browser(cx);
        for (language, starts) in [
            (Language::English, super::QA_PROMPT),
            (
                Language::Spanish,
                "Actúa como QA funcional y ejecuta pruebas end-to-end",
            ),
        ] {
            with_test_language(language, || {
                let at = cx.debug_bounds("browser-tab-qa").unwrap().center();
                cx.simulate_click(at, Modifiers::none());
                cx.run_until_parked();
            });
            assert!(!view.read_with(cx, |view, _| view.has_embedded_manual_editor()));
            let session = view.read_with(cx, |view, _| view.agent_session().unwrap());
            session.read_with(cx, |session, cx| {
                let env = session.launch_env(crate::features::genui::mode::mode(cx), cx);
                assert!(
                    env.iter()
                        .any(|(key, value)| key == "GENTLE_BROWSER_TAB" && value == "tab-9")
                );
                let draft = session.composer().read(cx).value();
                assert!(draft.starts_with(starts), "{draft}");
                assert!(draft.contains("qa-reports/"));
            });
            assert_focused_unsent(&session, cx);
            view.update_in(cx, BrowserView::end_agent);
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn manual_prompt_keeps_existing_text_and_focuses_the_same_chat(cx: &mut TestAppContext) {
        let (view, cx) = manual_browser(cx);
        view.update_in(cx, BrowserView::toggle_agent);
        let session = view.read_with(cx, |view, _| view.agent_session().unwrap());
        let composer = session.read_with(cx, |session, _| session.composer());
        composer.update_in(cx, |composer, window, cx| {
            composer.set_value("  Keep my draft  ", window, cx);
        });
        view.update_in(cx, BrowserView::toggle_agent);
        cx.run_until_parked();

        // The first click reopens a hidden chat; the second must not hide it.
        for _ in 0..2 {
            click_manual(cx);
            assert_eq!(
                view.read_with(cx, |view, _| view.agent_session()),
                Some(session.clone())
            );
            assert_eq!(
                composer
                    .read_with(cx, |composer, _| composer.value())
                    .as_str(),
                "  Keep my draft  "
            );
            assert_focused_unsent(&session, cx);
        }
    }

    #[gpui::test]
    fn external_manual_keeps_the_live_editor_beside_chat_after_close_and_reopen(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = manual_browser(cx);
        assert!(cx.debug_bounds("browser-tab-edit-manual").is_some());

        let (editor, first_page) = with_test_language(Language::English, || {
            click_manual(cx);
            let editor = cx.debug_bounds("manual-editor-title").unwrap();
            let chat = cx.debug_bounds("browser-tab-chat-card").unwrap();
            assert!(editor.right() <= chat.origin.x);
            assert!(cx.debug_bounds("browser-tab-edit-manual").is_none());
            assert!(cx.debug_bounds("manual-editor-close").is_none());

            let (editor, page) = view.update(cx, |view, cx| {
                let page = view
                    .panel()
                    .read(cx)
                    .surface()
                    .read(cx)
                    .external_page()
                    .unwrap()
                    .clone();
                view.append_pending_capture(None, "Open the next page.".into(), None, "grant", 1);
                cx.notify();
                (view.manual_editor.clone().unwrap(), page)
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("Open the next page.").is_some());
            (editor, page)
        });

        first_page.test_close();
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            let panel = view.panel().read(cx);
            assert_eq!(
                panel.manual_error.as_ref(),
                Some(&super::NativeFailure::new(super::chrome::CLOSED))
            );
        });
        assert!(cx.debug_bounds("manual-editor-title").is_some());
        click_manual(cx);
        view.read_with(cx, |view, cx| {
            assert_eq!(view.manual_editor.as_ref(), Some(&editor));
            let panel = view.panel().read(cx);
            assert!(panel.manual_error.is_none());
            let page = panel.surface().read(cx).external_page().unwrap();
            assert_ne!(page.identity(), first_page.identity());
            assert!(!page.is_closed());
        });
        assert!(cx.debug_bounds("Open the next page.").is_some());
    }

    fn click_editor(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    struct EmbeddedHarness {
        browser: Entity<BrowserView>,
        screen: Option<(Entity<ManualEditor>, Subscription)>,
        _subscription: Subscription,
    }

    impl Render for EmbeddedHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .child(self.browser.clone())
                .children(self.screen.as_ref().map(|(screen, _)| screen.clone()))
        }
    }

    fn embedded_capture(cx: &mut TestAppContext) -> (Entity<BrowserView>, &mut VisualTestContext) {
        use gentle_core::manual::{Capture, Mark};
        use gpui_kit::{px, size};
        use image::ImageEncoder as _;

        let (view, cx) = manual_browser(cx);
        cx.update(|window, cx| {
            let harness = cx.new(|cx: &mut Context<EmbeddedHarness>| {
                let subscription =
                    cx.subscribe_in(&view, window, |harness, browser, event, window, cx| {
                        let BrowserTabChanged::EditManualStep(step) = event else {
                            return;
                        };
                        let source = browser.read(cx).embedded_manual_editor().unwrap();
                        let screen = cx.new(|cx| {
                            let mut editor =
                                ManualEditor::new(browser, window, cx).returning_to(source);
                            editor.begin_step(step, window, cx);
                            editor
                        });
                        let sub = cx.subscribe(&screen, |harness, _, _, cx| {
                            harness.screen = None;
                            cx.notify();
                        });
                        harness.screen = Some((screen, sub));
                        cx.notify();
                    });
                EmbeddedHarness {
                    browser: view.clone(),
                    screen: None,
                    _subscription: subscription,
                }
            });
            window.replace_root(cx, |window, cx| {
                gpui_kit::base::Root::new(harness, window, cx)
            });
        });
        cx.simulate_resize(size(px(900.), px(1080.)));
        cx.run_until_parked();
        click_manual(cx);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &[64; 128 * 64 * 4],
                128,
                64,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        view.update(cx, |view, cx| {
            view.manual_draft_mut().append_pending_step(
                "g1",
                "Captured step".into(),
                Some(Capture {
                    png,
                    dimensions: [128, 64],
                    crop: None,
                    marks: vec![Mark::Number {
                        at: [0.5, 0.5],
                        number: 1,
                    }],
                }),
            );
            view.manual_draft_mut().mark_saved("saved".into());
            cx.notify();
        });
        cx.run_until_parked();
        (view, cx)
    }

    #[gpui::test]
    fn embedded_manual_asks_before_deleting_a_step(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (view, cx) = embedded_capture(cx);
        click_editor(cx, "manual-image-edit-step-g1");
        let delete = "manual-delete-step-step-g1";
        let capture = |cx: &VisualTestContext| {
            view.read_with(cx, |view, _| {
                let capture = view.manual_draft().steps()[0].capture.as_ref().unwrap();
                (
                    capture.png.clone(),
                    capture.dimensions,
                    capture.crop,
                    capture.marks.clone(),
                )
            })
        };
        let before = capture(cx);
        let unchanged = |cx: &VisualTestContext| {
            view.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(
                    draft.steps().len(),
                    1,
                    "Delete step removed the step before confirmation"
                );
                assert_eq!(draft.steps()[0].instruction, "Captured step");
                assert_eq!(draft.last_step_number(), 1);
                assert!(!draft.is_dirty());
            });
            assert_eq!(capture(cx), before);
        };
        click_editor(cx, delete);
        unchanged(cx);
        cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
        click_editor(cx, "manual-delete-step-cancel");
        cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        unchanged(cx);

        click_editor(cx, delete);
        click_editor(cx, "manual-delete-step-confirm");
        cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
        assert!(cx.debug_bounds("Captured step").is_none());
        view.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(draft.steps().is_empty());
            assert_eq!(draft.last_step_number(), 1);
            assert!(draft.is_dirty());
        });
    }

    #[gpui::test]
    fn embedded_storyboard_trash_confirms_before_mutating(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (view, cx) = embedded_capture(cx);
        let trash = "manual-card-trash-step-g1";
        for action in ["manual-delete-step-cancel", "manual-delete-step-confirm"] {
            click_editor(cx, trash);
            cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
            view.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.last_step_number(), 1);
                assert_eq!(draft.steps()[0].instruction, "Captured step");
                assert!(draft.steps()[0].capture.is_some());
                assert!(!draft.is_dirty());
            });
            click_editor(cx, action);
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            assert!(cx.debug_bounds("manual-step-screen-body").is_none());
        }
        assert!(cx.debug_bounds(trash).is_none());
        view.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(draft.steps().is_empty());
            assert_eq!(draft.last_step_number(), 1);
            assert!(draft.is_dirty());
        });
    }

    #[gpui::test]
    fn embedded_storyboard_adds_an_empty_card_to_its_process(cx: &mut TestAppContext) {
        let (view, cx) = embedded_capture(cx);
        view.update(cx, |view, cx| {
            let draft = view.manual_draft_mut();
            let second = draft
                .create_process("Second".into(), String::new())
                .unwrap();
            draft
                .append_step_to(
                    second,
                    "g2",
                    "Other process".into(),
                    None,
                    gentle_core::manual::Pairing::Pending,
                )
                .unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click_editor(cx, "manual-add-card-1");
        let id = view.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            let mut steps = draft.steps_in_process(1);
            assert_eq!(steps.next().unwrap().id, "step-g1");
            let added = steps.next().unwrap();
            assert!(steps.next().is_none());
            assert!(added.instruction.is_empty() && added.notes.is_empty());
            assert!(added.capture.is_none());
            assert_eq!(draft.steps_in_process(2).count(), 1);
            assert!(draft.last_step_number() > 2);
            assert!(draft.is_dirty());
            added.id.clone()
        });
        // GPUI test selectors accept only static strings; the live allocator sets this ID.
        let selector = |prefix| &*Box::leak(format!("{prefix}-{id}").into_boxed_str());
        assert!(cx.debug_bounds(selector("manual-editor-notes")).is_some());
        assert!(
            cx.debug_bounds(selector("manual-replace-capture"))
                .is_some()
        );
        assert!(
            cx.debug_bounds(selector("manual-no-capture-preview"))
                .is_some()
        );
        click_editor(cx, "manual-image-done");
        assert!(
            cx.debug_bounds(selector("manual-no-capture-thumbnail"))
                .is_some()
        );
        assert!(cx.debug_bounds(selector("manual-selected-card")).is_some());
    }

    #[gpui::test]
    fn embedded_step_screen_navigates_manual_order_without_losing_edits(cx: &mut TestAppContext) {
        let (view, cx) = embedded_capture(cx);
        view.update(cx, |view, cx| {
            use gentle_core::manual::Pairing;
            let draft = view.manual_draft_mut();
            draft.create_process("Empty".into(), String::new()).unwrap();
            let last = draft.create_process("Last".into(), String::new()).unwrap();
            draft
                .append_step_to(last, "g2", "Last step".into(), None, Pairing::Pending)
                .unwrap();
            draft
                .append_step_to(1, "g3", "Before last".into(), None, Pairing::Pending)
                .unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click_editor(cx, "manual-image-edit-step-g1");
        click_editor(cx, "manual-step-previous");
        assert!(cx.debug_bounds("manual-editor-notes-step-g1").is_some());
        click_editor(cx, "manual-image-text");
        click_editor(cx, "manual-image-canvas");
        cx.simulate_input("Keep this label");
        click_editor(cx, "manual-step-next");
        assert!(cx.debug_bounds("manual-image-label-input").is_none());
        assert!(cx.debug_bounds("manual-editor-notes-step-g3").is_some());
        click_editor(cx, "manual-step-next");
        click_editor(cx, "manual-step-next");
        assert!(cx.debug_bounds("manual-editor-notes-step-g2").is_some());
        click_editor(cx, "manual-step-previous");
        assert!(cx.debug_bounds("manual-editor-notes-step-g3").is_some());
        click_editor(cx, "manual-step-next");
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(720.)));
        cx.run_until_parked();
        let card_is_visible = |cx: &mut VisualTestContext| {
            let viewport = cx.debug_bounds("manual-editor-steps").unwrap();
            let card = cx.debug_bounds("manual-step-card-step-g2").unwrap();
            viewport.contains(&card.center())
        };
        assert!(!card_is_visible(cx), "the final card starts offscreen");
        click_editor(cx, "manual-image-done");
        assert!(cx.debug_bounds("manual-selected-card-step-g2").is_some());
        assert!(card_is_visible(cx), "Back scrolls to the last edited card");
        view.read_with(cx, |view, _| {
            let marks = &view.manual_draft().steps()[0].capture.as_ref().unwrap().marks;
            assert!(marks.iter().any(|mark| matches!(mark, gentle_core::manual::Mark::Text { text, .. } if text.as_str() == "Keep this label")));
        });
    }

    #[gpui::test]
    fn embedded_storyboard_keeps_cards_visible_and_edits_only_the_selected_step(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = embedded_capture(cx);
        view.update(cx, |view, cx| {
            view.manual_draft_mut()
                .append_pending_step("g2", "Second step".into(), None);
            view.manual_draft_mut().mark_saved("saved".into());
            cx.notify();
        });
        cx.run_until_parked();
        for card in ["manual-step-card-step-g1", "manual-step-card-step-g2"] {
            assert!(cx.debug_bounds(card).is_some(), "missing {card}");
        }
        assert!(cx.debug_bounds("manual-editor-notes-step-g1").is_none());
        assert!(cx.debug_bounds("manual-editor-notes-step-g2").is_none());
        click_editor(cx, "manual-image-edit-step-g1");
        assert!(cx.debug_bounds("manual-image-canvas").is_some());
        assert!(cx.debug_bounds("manual-editor-notes-step-g1").is_some());
        assert!(cx.debug_bounds("manual-editor-notes-step-g2").is_none());
        click_editor(cx, "manual-image-crop");
        assert!(cx.debug_bounds("manual-image-hint-crop").is_some());
        assert!(cx.debug_bounds("manual-image-hint-select").is_none());
        click_editor(cx, "manual-image-done");
        assert!(cx.debug_bounds("manual-step-screen-body").is_none());
        assert!(cx.debug_bounds("manual-editor-notes-step-g1").is_none());
        let at = cx
            .debug_bounds("manual-step-thumbnail-step-g1")
            .unwrap()
            .center();
        cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 2,
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("manual-image-canvas").is_some());
        click_editor(cx, "manual-image-done");
        click_editor(cx, "manual-image-edit-step-g2");
        assert!(cx.debug_bounds("manual-image-canvas").is_none());
        assert!(cx.debug_bounds("manual-editor-notes-step-g1").is_none());
        assert!(cx.debug_bounds("manual-editor-notes-step-g2").is_some());
        assert!(cx.debug_bounds("manual-step-thumbnail-step-g1").is_some());
        view.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert_eq!(draft.steps().len(), 2);
            assert_eq!(draft.last_step_number(), 2);
            assert!(!draft.is_dirty());
        });
    }

    #[gpui::test]
    fn embedded_manual_offers_capture_replacement_for_each_step(cx: &mut TestAppContext) {
        let (view, cx) = embedded_capture(cx);
        view.update(cx, |view, cx| {
            view.manual_draft_mut()
                .append_pending_step("g2", "No capture yet".into(), None);
            cx.notify();
        });
        cx.run_until_parked();
        click_editor(cx, "manual-image-edit-step-g1");
        assert!(cx.debug_bounds("manual-replace-capture-step-g1").is_some());
        click_editor(cx, "manual-image-done");
        click_editor(cx, "manual-image-edit-step-g2");
        assert!(cx.debug_bounds("manual-replace-capture-step-g1").is_none());
        assert!(cx.debug_bounds("manual-replace-capture-step-g2").is_some());
    }

    #[gpui::test]
    fn manual_replacement_invalidates_only_the_replaced_steps_pairing(cx: &mut TestAppContext) {
        let (view, cx) = embedded_capture(cx);
        view.update(cx, |view, cx| {
            let original = view.manual_draft().steps()[0].capture.as_ref().unwrap();
            let replacement = gentle_core::manual::Capture {
                png: original.png.clone(),
                dimensions: original.dimensions,
                crop: None,
                marks: vec![],
            };
            let target = view.append_pending_capture(None, "Replace".into(), None, "grant", 1);
            let untouched = view.append_pending_capture(None, "Keep".into(), None, "grant", 1);
            let generation = view.manual_generation();
            assert!(matches!(
                view.take_pending_capture(&target, "grant", 1),
                Some(None)
            ));
            assert!(view.replace_manual_capture(&target, replacement));
            assert!(!view.finish_manual_step(&target, generation, true));
            assert!(view.take_pending_capture(&target, "grant", 1).is_none());
            assert!(matches!(
                view.take_pending_capture(&untouched, "grant", 1),
                Some(None)
            ));
            assert!(view.finish_manual_step(&untouched, generation, true));
            assert_eq!(
                view.manual_draft().steps()[1].pairing,
                gentle_core::manual::Pairing::UserConfirmed
            );
            cx.notify();
        });
    }

    #[gpui::test]
    fn embedded_manual_deletes_selected_marks_without_stealing_chat_keystrokes(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;

        let (view, cx) = embedded_capture(cx);
        let session = view.read_with(cx, |view, _| view.agent_session().unwrap());
        assert_focused_unsent(&session, cx);
        click_editor(cx, "manual-image-edit-step-g1");
        let select = |cx: &mut VisualTestContext| click_editor(cx, "manual-image-canvas");
        let mark_count = |cx: &VisualTestContext| {
            view.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.last_step_number(), 1);
                draft.steps()[0].capture.as_ref().unwrap().marks.len()
            })
        };
        let undo = if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        for key in ["delete", "backspace"] {
            select(cx);
            cx.simulate_keystrokes(key);
            assert_eq!(
                mark_count(cx),
                0,
                "{key} should delete the mark after selecting it beside the chat"
            );
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            cx.simulate_keystrokes(undo);
            assert_eq!(mark_count(cx), 1);
        }

        select(cx);
        click_editor(cx, "manual-image-done");
        click_manual(cx); // Generate manual refocuses the original chat composer.
        assert_focused_unsent(&session, cx);
        cx.simulate_keystrokes("backspace");
        assert_eq!(mark_count(cx), 1, "chat keystrokes must not delete a mark");
    }

    #[gpui::test]
    fn paired_chat_keeps_the_native_page_column_clear(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let cwd = std::env::temp_dir();
        let (view, cx) = cx.add_window_view(|window, cx| BrowserView::new(cwd.clone(), window, cx));
        cx.run_until_parked();
        let page = |cx: &mut VisualTestContext| cx.debug_bounds("browser-tab-page-column").unwrap();
        let full_width = page(cx).size.width;
        let session = view.update_in(cx, |view, window, cx| {
            // A restored pane binds to its new ID before preparing its chat.
            view.bind_pane(4, cwd.clone());
            view.bind_pane(9, cwd.clone());
            let session = view.prepare_agent(window, cx).unwrap();
            assert_eq!(session.read(cx).cwd(), &cwd);
            let mode = crate::features::genui::mode::mode(cx);
            let env = session.read(cx).launch_env(mode, cx);
            assert_eq!(
                env.iter()
                    .filter(|(key, _)| key == "GENTLE_BROWSER_TAB")
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>(),
                ["tab-9"]
            );
            // Draw a real SessionView without launching a real backend.
            session.update(cx, |session, _| session.suppress_backend_start());
            view.agent = Some(FloatingAgent::new(session.clone(), false));
            view.toggle_agent(window, cx);
            session
        });
        cx.run_until_parked();
        session.read_with(cx, |session, cx| {
            assert!(session.composer().read(cx).value().is_empty());
            assert_eq!(session.startup_prompt(), None);
        });
        let card = cx.debug_bounds("browser-tab-chat-card").unwrap();
        assert!(page(cx).right() <= card.origin.x);
        assert!(page(cx).size.width < full_width);

        view.update_in(cx, BrowserView::toggle_agent);
        cx.run_until_parked();
        assert_eq!(page(cx).size.width, full_width);
        assert!(cx.debug_bounds("browser-tab-chat-card").is_none());
        assert_eq!(
            view.read_with(cx, |view, _| view.agent_session()),
            Some(session.clone())
        );

        view.update_in(cx, BrowserView::toggle_agent);
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |view, _| view.agent_session()),
            Some(session)
        );
        assert!(cx.debug_bounds("browser-tab-chat-card").is_some());
        view.update_in(cx, BrowserView::end_agent);
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.agent_session()).is_none());
        assert_eq!(page(cx).size.width, full_width);
    }
}
