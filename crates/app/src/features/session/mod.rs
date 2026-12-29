//! One tab: a `gentle-shell --mode rpc` backend and its conversation UI.

use crate::shared::i18n::t;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use pi_rpc::UiAnswer;
use pi_rpc::desktop_rpc::DesktopMethod;

use crate::features::terminal::PreviewUrls;
use crate::shared::banner::intro::Intro;
use crate::shared::ui;
use gentle_core::double_interrupt::{self, Outcome};
use gentle_core::transcript::{NoticeLevel, Transcript};

pub(super) mod agent_window;
pub(in crate::features) mod agents;
mod attachments;
mod auto_title;
mod builtins;
mod events;
pub(super) mod floating_agent;
pub mod input_style;
mod known_models;
mod lifecycle;
mod reads;
mod remote;
mod rpc;
mod state;
mod submit;
mod switching;
mod view;
#[cfg(test)]
mod view_tests;
mod window_move;
#[cfg(all(test, unix))]
pub(in crate::features) use view_tests::Backend as TestBackend;

pub use agents::{AgentsPanel, AgentsTab};
pub(crate) use attachments::{Attachment, MAX_IMAGE_BYTES};
pub(crate) use reads::READ_DECIDE_WAIT;
pub(crate) use state::desktop::reads::{
    ReadFailure, ReadOutcome, ReadRequest, ReadSupport, ReadTicket,
};

actions!(session, [Abort, Stop, ToggleAgents, NewSession]);

pub const CONTEXT: &str = "GentleSession";

/// After an Esc that closed something, how long further Esc presses only
/// close things and never stop the turn.
const ESCAPE_SETTLE: std::time::Duration = std::time::Duration::from_millis(600);

/// Requests a tab makes of its window.
pub enum SessionEvent {
    OpenProviders,
    OpenCodexAccounts(gentle_core::codex_accounts::Feed),
    /// An extension's `notify`, for the window's notification center.
    /// Warnings and errors are also toasted by the tab itself.
    Notice {
        level: NoticeLevel,
        message: String,
    },
    /// A finished turn, a question or a nearly full context, for the
    /// notification center's count. Its sound is the tab's own.
    Alert(gentle_core::notifications::Alert),
    /// Something the window chrome shows may have changed: [`SessionView::title`],
    /// [`SessionView::is_running`], [`SessionView::session_file`],
    /// [`SessionView::conversation`], [`SessionView::cwd`] or
    /// [`SessionView::model_choices`]. Streaming
    /// output does not emit it, so the window need not redraw per token.
    ChromeChanged,
    /// A Gentle Shell command whose UI is terminal-only was run (typed or
    /// from the palette): open the app's own screen for it instead.
    OpenScreen(gentle_core::commands::Screen),
    /// The thinking level was set (and the backend took it): the window
    /// plays that level's surge.
    Effort(String),
    /// Gentle Design's canvas opened, refreshed or stopped: the window keeps
    /// it in its instance tray (or reloads the card already showing it).
    DesignCanvas(crate::features::browser::CanvasNotice),
    /// A shell tool is starting an emulator or simulator: the window follows
    /// that device in its instance tray, without opening a card.
    Device(gentle_core::devices::LaunchIntent),
    /// A shell tool drove a device (adb, simctl, Maestro…): the tray shows it
    /// as what the agent is doing with that device.
    DeviceCommand(gentle_core::devices::DeviceCommand),
    /// The user asked for a page (`/web`): the window shows it in a card.
    OpenWeb(String),
    /// A tool printed a local web app's URL: the window keeps it in its
    /// instance tray until the user looks.
    AgentWeb(String),
    /// Show this file in the file viewer, at this line (a code reference
    /// in a generative UI surface).
    OpenFile {
        path: std::path::PathBuf,
        line: Option<u32>,
    },
    /// A second Ctrl+C on the idle agent: close its pane, as ⌘W does (its
    /// confirmations included).
    CloseRequested,
    /// The tab's folder is gone and the person chose a new conversation in
    /// the workspace's folder: the window moves the tab there
    /// ([`SessionView::change_cwd`]), leaving its saved one behind.
    NewInWorkspace,
}

/// What the window reads from a tab, to emit [`SessionEvent::ChromeChanged`]
/// only when it differs.
#[derive(PartialEq)]
struct Chrome {
    cwd: PathBuf,
    title: String,
    running: bool,
    needs_you: bool,
    background: gentle_core::background::Background,
    session_file: Option<PathBuf>,
    conversation: u64,
    models: u64,
    skills: usize,
}

type NoticeRenderer = Box<dyn Fn() -> String>;

pub struct SessionView {
    cwd: PathBuf,
    backend: state::Backend,
    /// Gentle Desktop's RPC channel on this backend (see [`state::desktop`]).
    desktop: state::desktop::Desktop,
    /// Gentle Desktop's permission-mode state on this backend (see
    /// [`state::desktop::permission`]); it borrows `desktop`'s session.
    permission: state::desktop::permission::Permission,
    remote_mode_reply: Option<std::sync::mpsc::Sender<crate::features::remote::InventoryReply>>,
    /// A phone's review-mode change and the confirmation it holds a token for.
    remote_review: remote::RemoteReview,
    /// The phone's generative UI edits waiting for the extension's answer.
    remote_genui: rpc::RemoteGenUi,
    /// A `reload_credentials` sent after a sign-in, until it answers: a
    /// failure falls back to restarting the tab.
    credentials_reload: Option<ReadTicket>,
    transcript: Transcript,
    /// Rendered Markdown per (item, block): the state, the byte length of
    /// the shown text already pushed and how many Mermaid diagrams it showed
    /// drawn (a new drawing replaces source, so the text is set again).
    markdown: HashMap<(usize, usize), (Entity<TextViewState>, usize, usize)>,
    /// Source and segmentation plan for rendered blocks, discarded on transcript changes.
    segment_plans:
        std::cell::RefCell<HashMap<(usize, usize), (String, gentle_core::markdown::MarkdownPlan)>>,
    /// Which code spans in the answers name a file under `cwd` (see
    /// `view::paths`); remade with `cwd`.
    paths: std::sync::Arc<view::PathLookup>,
    /// The conversation's Mermaid diagrams, drawn by the diagram renderer.
    diagrams: std::sync::Arc<crate::features::files::MermaidDiagrams>,
    /// The `data:` images messages you sent show, decoded once.
    bubble_images: std::sync::Arc<crate::features::files::EmbeddedImages>,
    expanded: HashSet<usize>,
    /// Expanded answer code cards, keyed by item, text block and source offset.
    expanded_code: HashSet<(usize, usize, usize)>,
    /// Generative UI surfaces the agent showed (`gentle_ui`), rebuilt
    /// from the transcript.
    genui: crate::features::genui::GenUi,
    /// The Agent UI mode this tab's backend was last given (at launch or
    /// by command); a different choice in Configuration gets sent to it.
    genui_mode: gentle_core::genui::mode::Mode,
    /// The canvas this agent was opened beside to read and draw on (the
    /// canvas extension's tools act on it).
    canvas: Option<PathBuf>,
    /// The browser page this agent was opened beside.
    browser_tab: Option<String>,
    /// The loopback dev-server URLs this agent printed, for the phone's previews.
    previews: PreviewUrls,
    /// The Osdy Office id of the saved pane this agent was restored from, for
    /// the agent's whole life; one opened new has none and goes by its own id.
    office_id: Option<String>,
    manual_grant: std::cell::RefCell<Option<String>>,
    /// Where this tab's agent runs (`features::backend`), fixed when it
    /// first starts so a restart resumes its conversation in the same place.
    runs_on: Option<gentle_core::backend::Backend>,
    /// This conversation is on screen with nothing over the window (the
    /// workspace says so): its web views may show.
    web_shown: bool,
    composer: Entity<TextareaState>,
    held: gentle_core::held_queue::HeldQueue<state::HeldAttachments>,
    held_edit: Option<(usize, Entity<TextareaState>)>,
    /// The composer has the keyboard: its border takes the accent.
    composer_focused: bool,
    /// When the composer last took the keyboard: its pulse plays for
    /// `PULSE` from then (see `composer_shell`), a frame at a time.
    composer_pulse: Option<std::time::Instant>,
    /// Particles floating up from the caret as you type: when each was
    /// emitted, where, and its number (for its sprite, drift and size).
    typing_particles: Vec<(std::time::Instant, Point<Pixels>, usize)>,
    particles_emitted: usize,
    /// The last keystroke and its number, for the Shake and Glow effects.
    typing_hit: Option<(std::time::Instant, usize)>,
    /// The keystroke streak the Combo effect shows.
    typing_combo: gentle_core::typing_effects::Combo,
    /// Sparks and ripples from the caret: when, where and their number.
    typing_marks: Vec<(std::time::Instant, Point<Pixels>, usize)>,
    /// Letters popping over where they were typed: when, their center and
    /// the letter.
    typing_pops: Vec<(std::time::Instant, Point<Pixels>, char)>,
    /// The composer's text length last time, to tell typing from deleting.
    composer_len: usize,
    /// The `@` file menu's files and highlight (see `view::path_menu`):
    /// references are inline text, so nothing here becomes a tile.
    path_menu: view::PathMenu,
    /// A selection in an answer being offered as a quote (see `view::quote`).
    quoting: view::Quoting,
    /// Images waiting to go with the next prompt, shown as the numbered
    /// thumbnails of its strip and sent in that order.
    attachments: Vec<attachments::Attachment>,
    /// Regular files waiting to go with the next prompt, shown as cards in
    /// the same strip and sent as paths in the prompt's `message`.
    files: Vec<attachments::AttachedFile>,
    /// The attached files are being checked against the disk, off the UI
    /// thread, before the prompt is sent (see `submit`): a second Enter while
    /// one runs starts nothing, so a press sends once. Every answer clears it
    /// before it decides, whatever it decides (a composer the user changed
    /// while the check was out included), so it can never keep the next Enter
    /// from asking the disk again. It is a field of this view, so a view
    /// dropped while its check is out takes the flag with it: nothing else
    /// holds or inherits it.
    checking_files: bool,
    /// Long pastes waiting to go with the next prompt, each sent in place
    /// of its `[Pasted text #N]` token: the N-th is `pasted[N - 1]`.
    pasted: Vec<attachments::PastedText>,
    /// Decoded conversation images, by data hash.
    image_cache: attachments::ImageCache,
    extension: state::ExtensionUi,
    dialog_input: Entity<TextareaState>,
    activity: state::TurnActivity,
    agents_panel: AgentsPanel,
    /// This session's live permission mode (Gentle Shell's `gentle:mode`
    /// status), and the default new sessions start in. Both follow Desktop
    /// RPC's `get_permission_mode` / `set_permission_mode` /
    /// `permission_mode_changed` once that slice answers. `default_mode`
    /// starts as `permission-mode.json`, only a placeholder until then and
    /// the source for an older Shell without Desktop RPC.
    mode: Option<gentle_core::gentle_state::PermissionMode>,
    default_mode: Option<gentle_core::gentle_state::PermissionMode>,
    _agents_ticker: Task<()>,
    /// The background job output on screen and its poll.
    job_output: agents::JobOutputView,
    todo: state::TodoIsland,
    git: state::GitStatus,
    models: state::Models,
    usage: state::Usage,
    commands: Vec<(String, String)>,
    /// The prompts sent from this tab, for ↑/↓ in the composer.
    prompt_history: gentle_core::prompt_history::PromptHistory,
    /// Each skill's folder, by name (without `skill:`).
    skill_dirs: Vec<(String, PathBuf)>,
    session_name: Option<String>,
    session_file: Option<PathBuf>,
    /// Which conversation the tab shows, counting each time another one
    /// replaces it on this backend (⌘N, `/new`, `/clone`, switching to
    /// another session); a restart or resume on the same one keeps it.
    conversation: u64,
    /// The conversation (see `conversation`) whose model-written title was
    /// already asked for: one request per conversation.
    titled: Option<(u64, u64)>,
    /// The first message waiting for the session's model to name the chat.
    title_pending: Option<((u64, u64), String)>,
    /// The conversation (see `title_key`) someone named by hand: a
    /// model-written title never replaces it, even before the backend answers.
    named_by_hand: Option<(u64, u64)>,
    /// Counts folder changes, which start a conversation without counting it
    /// in `conversation`.
    title_epoch: u64,
    /// The conversation (see `title_key`) whose `get_state` answered last, and
    /// its `messageCount` then.
    state_seen: Option<((u64, u64), u64)>,
    /// See [`state::Replacements`].
    replacements: state::Replacements,
    title: Option<String>,
    active_shell: Option<usize>,
    banner: crate::shared::banner::BannerConfig,
    /// The empty conversation's opening, picked once for this agent.
    intro: Intro,
    /// When the opening was first drawn. It runs on this clock wherever and
    /// however often the hero is drawn again, so it never starts over.
    intro_started: std::rc::Rc<std::cell::OnceCell<std::time::Instant>>,
    /// The conversation's virtualized list and its per-item display caches.
    list: view::TranscriptList,
    /// Where the live indicators of the conversation and the composer sit,
    /// and the layer that draws them moving (see [`crate::shared::overlay`]).
    live_slots: crate::shared::overlay::LiveSlots,
    live_layer: Entity<crate::shared::overlay::LiveLayer>,
    /// What the window was last told about: see [`SessionEvent::ChromeChanged`].
    chrome: Option<Chrome>,
    /// The pane's own width, measured each frame; narrow layouts adapt to it.
    pane_width: std::rc::Rc<std::cell::Cell<f32>>,
    /// Files are being dragged over this tab: it wears its drop veil. Written
    /// in two places: [`SessionView::follow_file_drag`], from every drag move
    /// of a file drag, and the frame itself, which clears it once no drag is
    /// live any more (a drop, a release elsewhere, a cancelled drag, a drag
    /// that left the window), since GPUI has no drag-leave hook.
    drop_over: bool,
    focus_handle: FocusHandle,
    _io: Task<()>,
    /// Starts the backend once setup stops installing (`start_after_setup`).
    _after_setup: Task<()>,
    /// Reads the resumed session file while the backend starts; a restart
    /// drops it with the read.
    _preload: Task<()>,
    _subscriptions: Vec<Subscription>,
    /// View-only state: live timers, the prompt in flight, picker highlights.
    live: view::Live,
    /// The picker owns its tickets even when a conversation replaces `live`.
    profiles: view::ProfileList,
    profile_picker_focus: FocusHandle,
    model_search: Entity<InputState>,
    model_search_language: gentle_core::i18n::Language,
    composer_language: gentle_core::i18n::Language,
    /// This tab's composer placeholder (English key, see `composer_placeholder`).
    composer_placeholder: &'static str,
    composer_placeholder_since: Option<std::time::Instant>,
    composer_placeholder_tick: Option<Task<()>>,
    /// Only app-owned notices have a renderer; Shell payloads stay verbatim.
    localized_notices: HashMap<usize, NoticeRenderer>,
    /// The `notify` output of the extension command last sent.
    capture: Option<builtins::Capture>,
    /// Numbers [`builtins::Capture`]s, to match Pi's replies.
    capture_seq: u64,
    /// This tab's window, for work that finishes outside a window update.
    window_handle: AnyWindowHandle,
    /// The local UTC offset in seconds, read once per tab: the plan-limits
    /// chip's reset clock uses it (never a `date` call per frame).
    local_offset: std::cell::OnceCell<i64>,
    /// When the plan-limits chip last asked for the subscription usage while
    /// it had nothing to show: the chip is hidden without data, so it can't
    /// wait for its card to open (at most once per `PLAN_SEED_EVERY`).
    plan_seed_asked: std::cell::Cell<Option<std::time::Instant>>,
}

/// An agent's opening for a random `seed`: either one, half the time.
fn pick_intro(seed: u64) -> Intro {
    if seed.is_multiple_of(2) {
        Intro::Orbit
    } else {
        Intro::Terminal
    }
}

impl EventEmitter<SessionEvent> for SessionView {}

impl SessionView {
    /// `start_now: false` defers the backend until [`Self::ensure_started`]
    /// (tabs that are not shown yet); `prompt` and a resumed session still
    /// run once it starts.
    pub fn new(
        cwd: PathBuf,
        prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        start_now: bool,
    ) -> Self {
        // One playful line per tab, picked at random.
        let composer_placeholder = gentle_core::composer_placeholder::pick(
            std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), cx.entity_id()),
        );
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .submit_on_enter(true)
        });
        let dialog_input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8));
        let profile_picker_focus = cx.focus_handle();
        let model_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("Search models…")));
        let id = cx.entity_id();
        cx.on_release(move |this, cx| {
            crate::shared::agent_chat::set_working(id, false, cx);
            crate::features::pets::forget(id, cx);
            // GPUI keeps decoded images until told to drop them.
            this.image_cache.release_all(cx);
            this.close_dialogs(id, cx);
            for attachment in this.attachments.iter().chain(
                this.held
                    .iter()
                    .flat_map(|message| &message.attachments.images),
            ) {
                attachment.image.clone().remove_asset(cx);
            }
        })
        .detach();
        let weak = cx.entity().downgrade();
        crate::features::diagnostics::watch_tab(weak.clone());
        // Window-bound, at the indices `window_move` replaces.
        let subscriptions = vec![
            Self::subscribe_composer(&composer, window, cx),
            Self::subscribe_dialog(&dialog_input, window, cx),
            cx.subscribe(&model_search, |this, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    this.model_query_changed(cx);
                }
            }),
            cx.on_focus_out(&profile_picker_focus, window, |this, _, window, cx| {
                this.set_profile_picker(false, window, cx);
            }),
            // Ctrl+C must beat Copy (Ctrl+C off macOS) unless text is
            // selected, and every other key drops its pending first press.
            // The model picker's, the `@` file menu's and the `/` menu's
            // ↑/↓/Enter must beat the focused search field and composer (and
            // the `@` menu's arrows beat ↑/↓ prompt history).
            cx.intercept_keystrokes(move |event, window, cx| {
                let consumed = weak
                    .update(cx, |this, cx| {
                        this.interrupt_key(&event.keystroke, window, cx)
                            || this.model_picker_key(&event.keystroke, window, cx)
                            || this.profile_picker_key(&event.keystroke, window, cx)
                            || this.path_menu_key(&event.keystroke, window, cx)
                            || this.history_key(&event.keystroke, window, cx)
                            || this.slash_menu_key(&event.keystroke, window, cx)
                            || this.effort_key(&event.keystroke, window, cx)
                    })
                    .unwrap_or(false);
                if consumed {
                    cx.stop_propagation();
                }
            }),
            // Configuration › Agent UI changed: tell this tab's extension.
            crate::features::genui::mode::follow(cx, |this, _, cx| this.sync_genui_mode(cx)),
            // The diagram renderer was installed (or failed), or the theme
            // turned light or dark: draw Mermaid blocks already shown in its
            // colors, or show why not.
            cx.observe_global::<crate::features::files::DiagramRendererState>(|this, cx| {
                this.redraw_diagrams(cx)
            }),
            cx.observe_global::<crate::shared::themes::Themes>(|this, cx| this.redraw_diagrams(cx)),
            // Configuration › Appearance › Input style changed: draw in it.
            input_style::follow(cx),
            cx.observe_global::<crate::shared::agent_chat::Preferences>(|_, cx| cx.notify()),
            // The plan-limits chip reads Osdy Usage.
            cx.observe_global::<crate::features::usage::osdy::OsdyUsage>(|_, cx| cx.notify()),
            // Back from a terminal or another app: the branch may have changed.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active()
                    && crate::shared::agent_chat::get(
                        crate::shared::agent_chat::Preference::ShowGitBranch,
                        cx,
                    )
                {
                    this.refresh_git_soon(cx);
                }
            }),
        ];
        let live_slots = crate::shared::overlay::LiveSlots::default();
        let live_layer = cx.new(|_| crate::shared::overlay::LiveLayer::new(live_slots.clone()));
        let paths = std::sync::Arc::new(view::PathLookup::new(cwd.clone()));
        let mut this = Self {
            cwd,
            backend: state::Backend::new(prompt),
            desktop: state::desktop::Desktop::default(),
            permission: state::desktop::permission::Permission::default(),
            remote_mode_reply: None,
            remote_review: Default::default(),
            remote_genui: Default::default(),
            transcript: Transcript::default(),
            markdown: HashMap::new(),
            segment_plans: Default::default(),
            paths,
            diagrams: Default::default(),
            bubble_images: Default::default(),
            expanded: HashSet::new(),
            expanded_code: HashSet::new(),
            genui: Default::default(),
            genui_mode: crate::features::genui::mode::mode(cx),
            canvas: None,
            browser_tab: None,
            previews: PreviewUrls::default(),
            office_id: None,
            manual_grant: Default::default(),
            runs_on: None,
            web_shown: false,
            composer,
            held: Default::default(),
            held_edit: None,
            composer_focused: false,
            composer_pulse: None,
            typing_particles: Vec::new(),
            particles_emitted: 0,
            typing_hit: None,
            typing_combo: Default::default(),
            typing_marks: Vec::new(),
            typing_pops: Vec::new(),
            composer_len: 0,
            path_menu: view::PathMenu::default(),
            quoting: view::Quoting::default(),
            attachments: Vec::new(),
            files: Vec::new(),
            checking_files: false,
            pasted: Vec::new(),
            image_cache: attachments::ImageCache::default(),
            extension: state::ExtensionUi::default(),
            dialog_input,
            activity: state::TurnActivity::default(),
            agents_panel: AgentsPanel::default(),
            mode: None,
            default_mode: crate::shared::gentle_state::read_default_mode(
                &pi_rpc::resolve_homes().config,
            ),
            _agents_ticker: Task::ready(()),
            job_output: agents::JobOutputView::default(),
            todo: state::TodoIsland::default(),
            git: state::GitStatus::default(),
            models: state::Models::default(),
            usage: state::Usage::default(),
            pane_width: std::rc::Rc::new(std::cell::Cell::new(10_000.)),
            drop_over: false,
            commands: Vec::new(),
            prompt_history: Default::default(),
            skill_dirs: Vec::new(),
            session_name: None,
            session_file: None,
            conversation: 0,
            titled: None,
            title_pending: None,
            named_by_hand: None,
            title_epoch: 0,
            state_seen: None,
            replacements: Default::default(),
            title: None,
            active_shell: None,
            credentials_reload: None,
            banner: crate::shared::banner::read_config(&pi_rpc::resolve_homes().config),
            intro: pick_intro(std::hash::BuildHasher::hash_one(
                &std::hash::RandomState::new(),
                cx.entity_id(),
            )),
            intro_started: Default::default(),
            list: view::TranscriptList::new(),
            live_slots,
            live_layer,
            chrome: None,
            focus_handle: cx.focus_handle(),
            _io: Task::ready(()),
            _after_setup: Task::ready(()),
            _preload: Task::ready(()),
            _subscriptions: subscriptions,
            live: view::Live::default(),
            profiles: view::ProfileList::default(),
            profile_picker_focus,
            model_search,
            model_search_language: crate::shared::i18n::language(),
            composer_language: crate::shared::i18n::language(),
            composer_placeholder,
            composer_placeholder_since: None,
            composer_placeholder_tick: None,
            localized_notices: HashMap::new(),
            capture: None,
            capture_seq: 0,
            window_handle: window.window_handle(),
            local_offset: std::cell::OnceCell::new(),
            plan_seed_asked: std::cell::Cell::new(None),
        };
        if start_now {
            this.ensure_started(window, cx);
        }
        this
    }

    /// The layer this view's live indicators move on (pulses, shimmers,
    /// spinners, the composer's orbit; see [`crate::shared::overlay`]).
    /// Whatever draws this view draws the layer right after it, over its
    /// bounds, outside this view: a frame of the layer then redraws the
    /// layer and the views above it, and this view is reused from cache.
    /// Without it the indicators don't show.
    pub fn live_layer(&self) -> Entity<crate::shared::overlay::LiveLayer> {
        self.live_layer.clone()
    }

    pub fn title(&self) -> String {
        self.session_name
            .clone()
            .or_else(|| self.title.clone())
            .unwrap_or_else(|| ui::split_path(&self.cwd).1)
    }

    pub fn cwd(&self) -> &PathBuf {
        &self.cwd
    }

    /// The dev servers this agent printed, with their cross-source print order.
    pub(crate) fn previews(&self) -> impl Iterator<Item = (u64, &str)> {
        self.previews.iter()
    }

    /// Read the remote transcript without consuming the view's dirty marker.
    pub(crate) fn remote_transcript(&self) -> (&[gentle_core::transcript::Item], bool, u64) {
        (
            &self.transcript.items,
            self.is_running(),
            self.conversation(),
        )
    }

    /// The branch and changes the branch label and change list last read.
    pub(crate) fn remote_git(&self) -> gentle_core::remote::git::Git {
        gentle_core::remote::git::Git::bounded(self.git.snapshot.as_ref())
    }

    pub(crate) fn office_id(&self) -> Option<&str> {
        self.office_id.as_deref()
    }

    pub(crate) fn set_office_id(&mut self, id: String) {
        self.office_id = Some(id);
    }

    pub(crate) fn office_state(&self, id: String) -> gentle_core::office::world::SessionState {
        gentle_core::office::world::SessionState {
            id,
            started: true,
            running: self.is_running(),
            needs_you: self.needs_you(),
            helpers: self.office_helpers(),
        }
    }

    /// What Osdy Office's side panel shows of this session.
    pub(crate) fn office_detail(&self) -> crate::features::office::Detail {
        crate::features::office::Detail {
            status: self.office_status(),
            running: self.is_running(),
            team: self.office_team(),
            question: self.office_question(),
            conversation: gentle_core::office::conversation::excerpt(&self.transcript.items),
            conversation_id: self.office_conversation(),
        }
    }

    /// The conversations this agent has had, and the folders it changed to.
    fn office_turn(&self) -> (u64, u64) {
        (self.replacements.done, self.title_epoch)
    }

    /// Which conversation a message sent now reaches. `None` while another one
    /// may be replacing it, and then until a `get_state` sent in the new one
    /// tells which it is: what is drawn until then may be the old one.
    pub(crate) fn office_conversation(&self) -> Option<crate::features::office::ConversationId> {
        let turn = self.office_turn();
        let changing =
            std::rc::Rc::strong_count(&self.replacements.asked) > 1 || self.desktop.switching();
        (!changing && self.replacements.state_turn == turn).then(|| {
            crate::features::office::ConversationId {
                turn,
                file: self.session_file(),
            }
        })
    }

    fn office_status(&self) -> String {
        use state::BackendStatus::*;
        if self.needs_you() {
            return t("Waiting for your answer…").into();
        }
        match &self.backend.status {
            Failed(_) | FolderMissing | Exited(_) => t("Stopped").into(),
            Starting if !self.backend.started => t("not started").into(),
            Starting => t("Starting…").into(),
            Ready(_) => self
                .pending_question_text()
                .or_else(|| self.current_tool_text())
                .unwrap_or_else(|| {
                    if self.is_running() {
                        t("working")
                    } else if !self.office_helpers().is_empty() {
                        t("its subagents are working")
                    } else {
                        t("idle")
                    }
                    .into()
                }),
        }
    }

    /// The front dialog. [`Self::answer_dialog_by_id`] answers the copy made
    /// for phones: without one, or when it was cut, only the tab can answer.
    pub(crate) fn office_question(&self) -> Option<crate::features::office::Question> {
        use gentle_core::remote::protocol::DialogKind;
        use pi_rpc::UiMethod;

        let dialog = self.extension.dialogs.front()?;
        let (title, kind) = match dialog.method.clone() {
            UiMethod::Select { title, options } => (title, DialogKind::Select { options }),
            UiMethod::Confirm { title, message } => (title, DialogKind::Confirm { message }),
            UiMethod::Input { title, placeholder } => (title, DialogKind::Input { placeholder }),
            UiMethod::Editor { title, prefill } => (title, DialogKind::Editor { prefill }),
            _ => return None,
        };
        let whole = dialog
            .wire
            .as_ref()
            .is_some_and(|wire| wire.title == title && wire.kind == kind);
        Some(crate::features::office::Question {
            id: dialog.id.clone(),
            serial: dialog.serial,
            title,
            form: whole.then_some(kind),
        })
    }

    pub(crate) fn remote_agent(&self, id: String) -> gentle_core::remote::protocol::Agent {
        use gentle_core::background::Light;
        use gentle_core::remote::protocol::{Agent, AgentState};

        let state = match self.backend.status {
            state::BackendStatus::Starting => AgentState::Starting,
            state::BackendStatus::Ready(_) => AgentState::Ready,
            state::BackendStatus::Failed(_)
            | state::BackendStatus::FolderMissing
            | state::BackendStatus::Exited(_) => AgentState::Failed,
        };
        let running = self.is_running();
        let dialogs = self
            .extension
            .dialogs
            .iter()
            .filter_map(|dialog| dialog.wire.clone())
            .collect();
        Agent {
            id,
            title: self.title(),
            cwd: self.cwd().to_string_lossy().into_owned(),
            state,
            light: Light::of(self.needs_you(), running, self.background()),
            running,
            mode: self.mode,
            dialogs,
        }
    }

    /// Read the folder's Git state again (after a branch switch made outside
    /// the conversation).
    pub fn refresh_branch(&mut self, cx: &mut Context<Self>) {
        self.refresh_git(cx);
    }

    /// The project and observation named by the session's Engram status.
    pub(crate) fn engram_status(&self) -> Option<(&str, gentle_core::engram::MemoryTarget)> {
        let status = self.extension.statuses.get("engram")?;
        Some((status, gentle_core::engram::status_target(status)?))
    }

    #[cfg(test)]
    pub(crate) fn suppress_backend_start(&mut self) {
        self.backend.started = true;
    }

    #[cfg(test)]
    pub(crate) fn expect_desktop_capabilities_for_test(&mut self) -> String {
        let probe = self.desktop.ready(true).sends.remove(0);
        let _ = self.desktop.outer(probe.generation, true);
        probe.request.request_id().to_string()
    }

    #[cfg(test)]
    pub(crate) fn receive_for_test(
        &mut self,
        batch: Vec<pi_rpc::Incoming>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_batch(batch, window, cx);
    }

    #[cfg(all(test, unix))]
    pub(in crate::features) fn set_process_for_test(
        &mut self,
        process: std::sync::Arc<pi_rpc::PiProcess>,
    ) {
        // As starting it does: the conversation to open went in at launch.
        self.session_file = self.backend.pending_session.take();
        self.backend.status = state::BackendStatus::Ready(process);
    }

    #[cfg(all(test, unix))]
    pub(in crate::features) fn refresh_state_for_test(&mut self, cx: &mut Context<Self>) {
        self.refresh_state(cx);
    }

    #[cfg(all(test, unix))]
    pub(in crate::features) fn close_dialogs_for_test(&mut self, cx: &mut Context<Self>) {
        self.close_dialogs(cx.entity_id(), cx);
    }

    #[cfg(test)]
    pub(crate) fn startup_prompt(&self) -> Option<&str> {
        self.backend.pending_prompt.as_deref()
    }

    /// Pairs this agent with a canvas; set before its backend starts.
    pub fn set_canvas(&mut self, path: PathBuf) {
        self.canvas = Some(path);
    }

    /// Pairs this agent with a browser tab; set before its backend starts.
    pub fn set_browser_tab(&mut self, name: String) {
        self.browser_tab = Some(name);
    }

    #[cfg(test)]
    pub(in crate::features) fn expect_reply_for_test(&mut self) {
        self.live.expect_reply("hello", Vec::new(), 0, true);
    }

    pub fn is_running(&self) -> bool {
        self.transcript.running
    }

    /// The backend answered (its model list came back), or it isn't coming
    /// up: it failed to start or exited. The window holds its startup checks
    /// until one tab's is, so they don't compete with that boot.
    pub fn backend_settled(&self) -> bool {
        match self.backend.status {
            state::BackendStatus::Starting => false,
            state::BackendStatus::Ready(_) => self.models.loaded,
            state::BackendStatus::Failed(_)
            | state::BackendStatus::Exited(_)
            | state::BackendStatus::FolderMissing => true,
        }
    }

    /// A `!command` runs in its backend.
    pub fn is_running_shell(&self) -> bool {
        self.active_shell.is_some()
    }

    /// Its backend was started and hasn't settled yet
    /// ([`Self::backend_settled`]): the window's startup checks wait on it.
    pub fn backend_booting(&self) -> bool {
        self.backend.started && !self.backend_settled()
    }

    /// Something was said here, a turn is running or a saved conversation
    /// is about to be resumed: moving this agent to another folder loses it.
    #[cfg(test)]
    fn has_conversation(&self) -> bool {
        self.transcript.running || !self.hero_shown() || self.backend.pending_session.is_some()
    }

    /// A dialog (a question, a confirmation) waits for an answer.
    pub fn needs_you(&self) -> bool {
        !self.extension.dialogs.is_empty()
    }

    /// What the corner pet shows for this agent.
    pub fn pet_turn(&self) -> crate::features::pets::Turn {
        let items = &self.transcript.items;
        let running = self.is_running();
        crate::features::pets::Turn {
            running,
            awaiting_user: self.needs_you() || self.desktop.sections().question_pending(),
            // Review tools only run during a turn; skip the scan otherwise.
            reviewing: running
                && self.transcript.running_tools() > 0
                && gentle_core::pets::reviewing(items),
            failed: !running && gentle_core::pets::last_turn_failed(items),
        }
    }

    /// A speech candidate derived only from data the session already has.
    pub(in crate::features) fn pet_bubble(
        &self,
        level: gentle_core::pet_voice::MessageLevel,
        state: gentle_core::pets::PetState,
    ) -> Option<gentle_core::pet_voice::Bubble> {
        use gentle_core::{
            pet_voice::{Bubble, BubbleEvent, MessageLevel},
            pets::PetState,
            transcript::{Item, ToolStatus},
        };

        if level == MessageLevel::None {
            return None;
        }
        let sections = self.desktop.sections();
        if state == PetState::Waiting {
            use pi_rpc::UiMethod;

            let title = self
                .extension
                .dialogs
                .front()
                .and_then(|dialog| match &dialog.method {
                    UiMethod::Select { title, .. }
                    | UiMethod::Confirm { title, .. }
                    | UiMethod::Input { title, .. }
                    | UiMethod::Editor { title, .. } => Some(title.as_str()),
                    _ => None,
                });
            return title
                .or_else(|| {
                    sections
                        .pending_question(std::time::Instant::now())
                        .map(|question| question.question.as_str())
                })
                .and_then(|title| level.select(BubbleEvent::Question(title)));
        }

        // Never walk the conversation on each streamed delta. Borrow the tail;
        // the selector bounds and filters the text before allocating details.
        let tail = || {
            self.transcript
                .items
                .iter()
                .rev()
                .take(24)
                .take_while(|item| !matches!(item, Item::User { .. }))
        };
        let assistant = tail().find(|item| matches!(item, Item::Assistant { .. }));
        if state == PetState::Failed {
            return assistant
                .and_then(|item| level.select(BubbleEvent::Transcript(item)))
                .or(Some(Bubble::Failed(None)));
        }
        if let Some(
            item @ Item::Tool {
                status: ToolStatus::Failed,
                ..
            },
        ) = tail().find(|item| matches!(item, Item::Tool { .. } | Item::Assistant { .. }))
        {
            return level.select(BubbleEvent::Transcript(item));
        }
        if !matches!(state, PetState::Running | PetState::Review) {
            return None;
        }
        let phase = || {
            sections
                .phase_label()
                .and_then(|phase| level.select(BubbleEvent::Phase(phase)))
        };
        if level == MessageLevel::StatesOnly {
            return phase().or(Some(Bubble::Phase(None)));
        }
        if let Some(item) = tail().find(|item| {
            matches!(
                item,
                Item::Tool {
                    status: ToolStatus::Running,
                    ..
                }
            )
        }) {
            return level.select(BubbleEvent::Transcript(item));
        }
        assistant
            .and_then(|item| match item {
                Item::Assistant {
                    streaming: true, ..
                } => level.select(BubbleEvent::Transcript(item)),
                _ => None,
            })
            .or_else(|| {
                self.todo
                    .tasks
                    .iter()
                    .find(|task| task.status == "in_progress")
                    .and_then(|task| level.select(BubbleEvent::Task(&task.title)))
            })
            .or_else(phase)
    }

    /// Whether this conversation is on screen with nothing over the window;
    /// an expanded HTML surface's web view hides otherwise.
    pub fn set_web_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.web_shown != shown {
            self.web_shown = shown;
            if !shown {
                self.composer_placeholder_tick = None;
                self.composer_placeholder_since = None;
            }
            self.genui.set_obscured(!shown, cx);
            cx.notify();
        }
    }

    pub fn composer(&self) -> Entity<TextareaState> {
        self.composer.clone()
    }

    /// Show an informational line in the conversation.
    pub fn note(&mut self, text: String, cx: &mut Context<Self>) {
        self.transcript.notice(NoticeLevel::Info, text);
        cx.notify();
    }

    fn localized_notice(&mut self, level: NoticeLevel, message: impl Fn() -> String + 'static) {
        let index = self.transcript.items.len();
        self.transcript.notice(level, message());
        self.localized_notices.insert(index, Box::new(message));
    }

    fn localized_note(&mut self, message: impl Fn() -> String + 'static, cx: &mut Context<Self>) {
        self.localized_notice(NoticeLevel::Info, message);
        cx.notify();
    }

    /// Commands for the `/` menu and the palette: Pi's built-ins the app
    /// runs, then the other Pi built-ins Gentle Shell's session feed lists
    /// (terminal-only ones marked), then Gentle Shell's, without the ones
    /// that do nothing here.
    pub fn commands(&self) -> Vec<gentle_core::commands::SlashCommand> {
        let localized = builtins::BUILTINS
            .iter()
            .map(|&(name, description)| (name, t(description)))
            .collect::<Vec<_>>();
        gentle_core::commands::menu(
            &localized,
            &self.desktop.sections().pi_commands(),
            &self.commands,
        )
    }

    /// The app-owned command's English search text, if this is one of its
    /// descriptions. Do not interpret descriptions reported by Gentle Shell.
    pub(crate) fn builtin_english_description(name: &str, detail: &str) -> Option<&'static str> {
        let &(_, english) = builtins::BUILTINS.iter().find(|&&(key, _)| key == name)?;
        gentle_core::i18n::Language::ALL
            .iter()
            .any(|&language| gentle_core::i18n::tr(language, english) == detail)
            .then_some(english)
    }

    /// Where skill `name` lives, if this tab's Gentle Shell has it.
    pub fn skill_dir(&self, name: &str) -> Option<PathBuf> {
        self.skill_dirs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, dir)| dir.clone())
    }

    /// The conversation this tab shows: a resume still in flight (or waiting
    /// for the backend to start) wins over the live session file.
    pub fn session_file(&self) -> Option<PathBuf> {
        self.backend
            .pending_session
            .clone()
            .or_else(|| self.session_file.clone())
    }

    /// See the field: which conversation the tab shows, so the window can
    /// tell a notice from an earlier one in the same pane.
    pub fn conversation(&self) -> u64 {
        self.conversation
    }

    /// Current model, then the reported default, then by provider, keeping catalog order.
    fn ordered_models(&self) -> Vec<state::ModelInfo> {
        let mut models = self.models.available.clone();
        let current = self
            .models
            .current
            .as_ref()
            .map(|m| format!("{}/{}", m.provider, m.id));
        // A backend restart or exit resets the channel before the next refresh.
        let default = if self.read_support(DesktopMethod::ListAgentDefinitions) == ReadSupport::Rpc
        {
            self.models.default.as_deref()
        } else {
            None
        };
        gentle_core::profiles::sort_like_shell(
            &mut models,
            |m| (m.provider.clone(), m.id.clone()),
            current.as_deref(),
            default,
        );
        models
    }

    pub fn model_choices(&self) -> Vec<(String, String, String, bool)> {
        self.ordered_models()
            .iter()
            .map(|m| {
                (
                    m.provider.clone(),
                    m.id.clone(),
                    m.name.clone(),
                    m.reasoning,
                )
            })
            .collect()
    }

    /// Opens the Agents window on `tab`.
    pub fn open_agents_panel(&mut self, tab: AgentsTab, cx: &mut Context<Self>) {
        self.agents_panel.tab = tab;
        self.open_agents(None, cx);
    }

    /// Tell the window when something it shows changed.
    fn sync_chrome(&mut self, cx: &mut Context<Self>) {
        let chrome = Chrome {
            cwd: self.cwd.clone(),
            title: self.title(),
            running: self.is_running(),
            needs_you: self.needs_you(),
            background: self.background(),
            session_file: self.session_file(),
            conversation: self.conversation,
            models: self.models.rev,
            skills: self.skill_dirs.len(),
        };
        // Every Pal animates from every agent; review and failure aren't in
        // the chrome, so this reports even when the chrome stays the same.
        crate::features::pets::report(
            cx.entity_id(),
            self.pet_turn(),
            !chrome.background.is_idle(),
            &self
                .cwd
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default(),
            cx,
        );
        if self.chrome.as_ref() != Some(&chrome) {
            crate::shared::agent_chat::set_working(
                cx.entity_id(),
                chrome.running || !chrome.background.is_idle(),
                cx,
            );
            self.chrome = Some(chrome);
            cx.emit(SessionEvent::ChromeChanged);
        }
    }

    fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// A warning toast, as extension warnings show.
    fn warn(&self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::warning(message), cx);
    }

    /// Put `text` on the clipboard and say so.
    fn copy_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toast(Notification::success(t("Copied to the clipboard.")), cx);
    }

    /// Run `f` with this tab's window, after the current update.
    fn in_window(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let _ = cx.update_window(handle, |_, window, cx| {
                let _ = this.update(cx, |this, cx| f(this, window, cx));
            });
        })
        .detach();
    }

    /// A toast in this tab's window, from code without one at hand.
    fn toast(&self, note: Notification, cx: &mut Context<Self>) {
        self.in_window(cx, move |_, window, cx| window.push_notification(note, cx));
    }

    /// Whether this tab's window is frontmost and focused (false inside an
    /// update of that window: use `Window::is_window_active` there).
    fn window_active(&self, cx: &mut App) -> bool {
        cx.update_window(self.window_handle, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    }

    fn on_new_session(&mut self, _: &NewSession, window: &mut Window, cx: &mut Context<Self>) {
        self.new_session(window, cx);
    }

    fn toggle_agents(&mut self, _: &ToggleAgents, _: &mut Window, cx: &mut Context<Self>) {
        if self.agents_panel.open {
            self.close_agents(cx);
        } else {
            self.open_agents(None, cx);
        }
    }

    /// Esc: close what's open (the Agents panel, then a dialog, then an
    /// expanded generative UI surface that doesn't have the keyboard; the
    /// `/` menu and the model picker close earlier, from the composer), and
    /// with nothing open stop the running turn or `!command` on a second Esc
    /// within [`double_interrupt::WINDOW`]: the first only shows "Press Esc
    /// again to stop", so a stray press never cancels the agent. An Esc right
    /// after one that closed something only propagates: a quick run of
    /// presses to close things never arms the stop either.
    fn abort(&mut self, _: &Abort, window: &mut Window, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        let closed = if self.agents_panel.open {
            self.close_agents(cx);
            true
        } else if !self.extension.dialogs.is_empty() {
            self.answer_dialog(UiAnswer::Cancelled, window, cx);
            true
        } else if !self.slash_menu_open(cx) && self.genui.collapse_on_escape(window, cx) {
            // The `/` menu, open over an expanded surface, closes first.
            cx.notify();
            true
        } else {
            false
        };
        if closed {
            self.live.escape_closed = Some(now);
            self.live.escape_stop.reset();
            return;
        }
        let settling = self
            .live
            .escape_closed
            .is_some_and(|at| now.duration_since(at) < ESCAPE_SETTLE);
        if !self.stoppable() || settling {
            self.live.escape_stop.reset();
            cx.propagate();
            return;
        }
        match self
            .live
            .escape_stop
            .press(now, true, self.live.escape_repeat)
        {
            Outcome::Interrupt => {}
            Outcome::Close => self.stop(cx),
            Outcome::Hint => {
                self.live.close_hints += 1;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(double_interrupt::WINDOW)
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.live.escape_stop.armed() == Some(now) {
                            this.live.escape_stop.reset();
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// ⌘. (Ctrl+. elsewhere): stop the running turn or `!command`.
    fn on_stop(&mut self, _: &Stop, _: &mut Window, cx: &mut Context<Self>) {
        if self.stoppable() {
            self.stop(cx);
        } else {
            cx.propagate();
        }
    }

    /// Ctrl+C in this tab, ahead of the key bindings. While a turn or
    /// `!command` runs it only stops it, as Esc does, and never arms the
    /// close; on the idle agent the first press shows the close hint for
    /// [`double_interrupt::WINDOW`] and a second within it asks the window to
    /// close the pane, as ⌘W does. Nothing reaches the agent. Off macOS
    /// Ctrl+C is also Copy, which wins while text is selected. Any other key
    /// starts over, and a held key never counts. A canvas's agent has no pane
    /// of its own: there Ctrl+C only stops.
    fn interrupt_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Esc's own press arms the stop (a held one is a repeat, never the
        // second press); any other key, Ctrl+C's copy included, starts over.
        if keystroke.key == "escape" {
            self.dismiss_quote(cx);
            self.live.escape_repeat = std::mem::replace(&mut self.live.escape_held, true);
        } else if self.live.escape_stop.reset() {
            cx.notify();
        }
        let m = &keystroke.modifiers;
        let interrupt =
            keystroke.key == "c" && m.control && !(m.platform || m.alt || m.shift || m.function);
        if !interrupt {
            self.live.interrupt_held = false;
            if self.live.double_interrupt.reset() {
                cx.notify();
            }
            return false;
        }
        if !self.focus_handle.contains_focused(window, cx)
            || (cfg!(not(target_os = "macos")) && self.has_selected_text(window, cx))
        {
            return false;
        }
        let held = std::mem::replace(&mut self.live.interrupt_held, true);
        let busy = self.stoppable();
        if busy && !held {
            self.stop(cx);
        }
        let now = std::time::Instant::now();
        let idle = !busy && self.canvas.is_none();
        match self.live.double_interrupt.press(now, idle, held) {
            Outcome::Interrupt => {}
            Outcome::Hint => {
                self.live.close_hints += 1;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(double_interrupt::WINDOW)
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.live.double_interrupt.armed() == Some(now) {
                            this.live.double_interrupt.reset();
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Outcome::Close => cx.emit(SessionEvent::CloseRequested),
        }
        cx.notify();
        true
    }

    /// Text selected in the composer, a dialog's field or the conversation:
    /// what Ctrl+C copies off macOS.
    fn has_selected_text(&self, window: &mut Window, cx: &mut App) -> bool {
        self.composer.read(cx).is_copyable()
            || self.dialog_input.read(cx).is_copyable()
            || !gpui_kit::base::TextSelection::selected_text(window, cx)
                .trim()
                .is_empty()
    }

    /// A key came up: a Ctrl+C after it is a new press, not a key repeat.
    fn on_key_up(&mut self, _: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.live.interrupt_held = false;
        self.live.escape_held = false;
    }
}

/// The wire permission mode for the picker's mode.
pub(in crate::features::session) fn to_desktop_mode(
    mode: gentle_core::gentle_state::PermissionMode,
) -> pi_rpc::desktop_rpc::PermissionMode {
    match mode {
        gentle_core::gentle_state::PermissionMode::Normal => {
            pi_rpc::desktop_rpc::PermissionMode::Normal
        }
        gentle_core::gentle_state::PermissionMode::Auto => {
            pi_rpc::desktop_rpc::PermissionMode::Auto
        }
        gentle_core::gentle_state::PermissionMode::Yolo => {
            pi_rpc::desktop_rpc::PermissionMode::Yolo
        }
        gentle_core::gentle_state::PermissionMode::SuperYolo => {
            pi_rpc::desktop_rpc::PermissionMode::SuperYolo
        }
    }
}

/// The picker's mode for a server-reported wire mode.
pub(in crate::features::session) fn from_desktop_mode(
    mode: pi_rpc::desktop_rpc::PermissionMode,
) -> gentle_core::gentle_state::PermissionMode {
    match mode {
        pi_rpc::desktop_rpc::PermissionMode::Normal => {
            gentle_core::gentle_state::PermissionMode::Normal
        }
        pi_rpc::desktop_rpc::PermissionMode::Auto => {
            gentle_core::gentle_state::PermissionMode::Auto
        }
        pi_rpc::desktop_rpc::PermissionMode::Yolo => {
            gentle_core::gentle_state::PermissionMode::Yolo
        }
        pi_rpc::desktop_rpc::PermissionMode::SuperYolo => {
            gentle_core::gentle_state::PermissionMode::SuperYolo
        }
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::gentle_state::PermissionMode;

    use super::{from_desktop_mode, to_desktop_mode};

    #[test]
    fn desktop_permission_modes_round_trip() {
        for mode in PermissionMode::ALL {
            assert_eq!(from_desktop_mode(to_desktop_mode(mode)), mode);
        }
    }
}
