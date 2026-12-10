//! Profiles: the native `/gentle:profiles` models screen. Profiles are named
//! routing snapshots in `<config home>/profiles.json`; the table edits one
//! profile's orchestrator and agent routes, and the footer decides where it
//! applies. Semantics follow gentle-pi `lib/agent-profiles.ts`,
//! `lib/model-routing-authority.ts`, `lib/agent-profile-pin.ts`,
//! `lib/profiles-orchestrator.ts` and the `RoutingTablePanel` handler in
//! `extensions/gentle-ai.ts`.
//!
//! The pure model (routing entries, the store format, pins, agent
//! frontmatter) is `gentle_core::profiles`. Here, `env` resolves the homes
//! and discovers agents, `files` reads and writes the store, routing and Pi
//! settings, `pins` the repository pin files, and `apply` materializes routes
//! and runs Make default. `ProfilesView` keeps its state and queries here; its
//! draft edits (`draft`), store actions (`actions`) and render (`view`) live
//! in child modules.
//!
//! When the tab's Gentle Shell serves its config over Desktop RPC
//! (`get_config`/`set_config`), the `profiles`, `profile_fallbacks` and
//! `pins` stores are read and written through it by name ([`Backend::Rpc`]),
//! and `models`, `subagents` and `managed_assets` are shown read-only;
//! publishing to the repository is its `repo` pin layer. The files are
//! written directly only when the Shell confirms it lacks those methods.
//! When the Shell also advertises `apply_profile`, Make default and Use in
//! this session are its own `/gentle:profiles` actions: the screen saves the
//! draft, sends the request, and shows the Shell's confirmation and notes.
//! An older Shell keeps the screen's own Make default (routing
//! materialization and Pi's settings on the files) and its `set_model`
//! switch. `list_agent_definitions` gives the agent list and Pi's default
//! orchestrator, and `clear_profile_binding` clears the session binding,
//! each only where advertised.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gentle_core::profiles::{
    ORCHESTRATOR, OrchestratorMode, PinStatus, ProfilesFile, RouteEntry, Routing, assignment_names,
    evaluate_pin,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use pi_rpc::desktop_rpc::{ConfigStore, ConfigWrite, DesktopMethod, SetConfigResult};

use crate::features::session::{ReadOutcome, ReadRequest, ReadSupport, ReadTicket, SessionView};
use crate::shared::i18n::{language, t};

mod actions;
mod apply;
mod draft;
mod env;
mod files;
mod pins;
mod remote;
#[cfg(test)]
mod tests;
mod text;
mod view;

use text::{ProfileText, profile_msg};

pub(crate) use env::{
    ConfigChange, ConfigFailure, ConfigOutcome, ConfigSupport, ConfigTicket, ProfileApply,
};
pub use gentle_core::profiles::ModelChoice;
pub(crate) use remote::{RemoteReply, remote_request};

use apply::DefaultPlan;
use env::{ConfigPort, Env, Landed, Remote, SCREEN_STORES, discover_agents};
use files::{
    Loaded, RpcLoad, load_screen, orchestrator_route, profiles_write, read_orchestrator_settings,
    reported_names, rpc_load,
};

/// How long the screen waits for the tab's Shell to report whether it serves
/// the config stores before saying so instead of spinning.
const SUPPORT_DEADLINE: Duration = Duration::from_secs(15);

/// What the screen does once one of its config writes lands.
type Then = Box<dyn FnOnce(&mut ProfilesView, &SetConfigResult, &mut Context<ProfilesView>)>;

/// Where the screen's stores are read and written.
enum Backend {
    /// The tab's Shell has not said yet whether it serves them.
    Undecided,
    /// Directly in the files (`env`, `files`, `pins`).
    Legacy,
    /// Through the tab's Desktop RPC session.
    Rpc(Box<Remote<Then>>),
}

/// The tab's session as the screen's [`ConfigPort`].
struct SessionPort<'a> {
    session: &'a Entity<SessionView>,
    cx: &'a mut App,
}

impl ConfigPort for SessionPort<'_> {
    fn get(&mut self, store: ConfigStore) -> Result<ConfigTicket, ConfigFailure> {
        self.session
            .update(self.cx, |session, cx| session.config_get(store, cx))
    }

    fn set(
        &mut self,
        write: ConfigWrite,
        expected_revision: String,
    ) -> Result<ConfigTicket, ConfigFailure> {
        self.session.update(self.cx, |session, cx| {
            session.config_set(write, expected_revision, cx)
        })
    }

    fn apply(&mut self, request: ProfileApply) -> Result<ConfigTicket, ConfigFailure> {
        self.session.update(self.cx, |session, cx| {
            session.config_apply_profile(request, cx)
        })
    }
}

pub enum ProfilesEvent {
    Close,
    /// Apply the profile to the running session: send RPC `set_model` with
    /// `model` (provider, id) and then `set_thinking_level` with `thinking`.
    /// `None` means the profile leaves the orchestrator untouched. The draft
    /// was saved to `profiles.json` first when it had edits. Only for a Shell
    /// without `apply_profile`, which otherwise switches the session itself.
    UseInSession {
        profile: String,
        model: Option<(String, String)>,
        thinking: Option<String>,
    },
    /// Make default finished outside a pinned repository: the TUI also moves
    /// the running session to the new default orchestrator. Send RPC
    /// `set_model` (provider, id) and, when `thinking` is set,
    /// `set_thinking_level`. Files were already written (`Changed` follows).
    /// Only for a Shell without `apply_profile`.
    SwitchOrchestrator {
        model: (String, String),
        thinking: Option<String>,
    },
    /// Send this slash command as a prompt (`/gentle:profiles clear`,
    /// `/gentle:profiles publish <name>`).
    RunCommand(String),
    /// `profiles.json`, routing, pins or Pi settings were written.
    Changed,
}

/// Carry out what the screen asks of `session` (its tab): a slash command,
/// or a model switch the screen made without `apply_profile`. Closing and
/// store changes are the caller's.
pub(crate) fn forward_to_session(
    session: &Entity<SessionView>,
    event: &ProfilesEvent,
    cx: &mut App,
) {
    match event {
        ProfilesEvent::Close | ProfilesEvent::Changed => {}
        ProfilesEvent::RunCommand(text) => {
            let text = text.clone();
            session.update(cx, |s, cx| s.run_prompt(text, cx));
        }
        ProfilesEvent::SwitchOrchestrator { model, thinking } => {
            let ((provider, id), thinking) = (model.clone(), thinking.clone());
            session.update(cx, |s, cx| {
                s.send_command(
                    serde_json::json!({"type": "set_model", "provider": provider, "modelId": id}),
                    cx,
                );
                if let Some(level) = thinking {
                    s.send_command(
                        serde_json::json!({"type": "set_thinking_level", "level": level}),
                        cx,
                    );
                }
            });
        }
        ProfilesEvent::UseInSession {
            profile,
            model,
            thinking,
        } => {
            let (profile, model, thinking) = (profile.clone(), model.clone(), thinking.clone());
            let note = t("Profile “{profile}” applied to this session's orchestrator; helpers keep the routing this session started with.").replace("{profile}", &profile);
            session.update(cx, |s, cx| {
                s.note(note, cx);
                s.set_session_profile(Some(profile), cx);
                if let Some((provider, id)) = model {
                    s.send_command(serde_json::json!({"type": "set_model", "provider": provider, "modelId": id}), cx);
                }
                if let Some(level) = thinking {
                    s.send_command(serde_json::json!({"type": "set_thinking_level", "level": level}), cx);
                }
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Info,
    Good,
    Bad,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameMode {
    New,
    Duplicate,
    Rename,
}

#[derive(Clone, PartialEq, Eq)]
enum Leave {
    Switch(String),
    New,
    Duplicate,
    Close,
}

enum Confirm {
    Unsaved(Leave),
    Delete(String),
    MakeDefault(DefaultPlan),
    /// An import names a profile that exists: replace its routing?
    ReplaceImport(gentle_core::profiles::ProfileExport),
    /// Gentle Shell's own dialog for an `apply_profile`, shown exactly:
    /// Apply resends `retry` (the same request with the token), Cancel sends
    /// nothing.
    ApplyProfile {
        title: String,
        message: String,
        retry: ProfileApply,
    },
}

/// Rows: the orchestrator, "every agent", then each assignment name.
const ALL_ROW: &str = "__all";

pub struct ProfilesView {
    env: Option<Env>,
    cwd: PathBuf,
    /// The tab whose Gentle Shell owns the config, when there is one.
    session: Option<Entity<SessionView>>,
    backend: Backend,
    /// The agent names and Pi's default were read (they are not config
    /// stores: Gentle Shell's `list_agent_definitions` where it offers that,
    /// else the files).
    local_loaded: bool,
    /// The `list_agent_definitions` read in flight, and whether its answer
    /// is a full load (names too) or only Pi's default after an apply.
    definitions: Option<(ReadTicket, bool)>,
    /// The `clear_profile_binding` in flight.
    clearing: Option<ConfigTicket>,
    /// A seed for a missing `profiles` store is being written.
    seeding: bool,
    /// The `profiles` store was read while other reads were in flight; the
    /// last one to land re-selects ([`Self::adopt_rpc`]).
    profiles_moved: bool,
    /// Background file jobs still running.
    io_jobs: usize,
    models: Rc<Vec<ModelChoice>>,
    loading: bool,
    error: Option<ProfileText>,
    file: ProfilesFile,
    names: Vec<String>,
    pin: Option<PinStatus>,
    notices: Vec<ProfileText>,
    /// Pi's current `settings.json` default orchestrator.
    pi_default: Option<RouteEntry>,
    /// The profile the tab's session is bound to (see
    /// [`SessionView::session_profile`]).
    in_session: Option<String>,
    selected: Option<String>,
    stored: Routing,
    draft: Routing,
    /// The shown profile's orchestrator mode as saved, and as edited.
    stored_mode: OrchestratorMode,
    draft_mode: OrchestratorMode,
    /// The shown profile's Controlled Engineering option as saved, and as
    /// edited.
    stored_controlled: bool,
    draft_controlled: bool,
    status: Option<(ProfileText, Tone)>,
    busy: bool,
    name_mode: Option<NameMode>,
    name_input: Entity<InputState>,
    name_placeholder_lang: gentle_core::i18n::Language,
    custom_target: Option<String>,
    custom_input: Entity<InputState>,
    confirm: Option<Confirm>,
    /// The route row whose model picker is open, and the picker's search,
    /// highlighted row and scroll.
    model_menu: Option<String>,
    model_search: Entity<InputState>,
    model_placeholder_lang: gentle_core::i18n::Language,
    model_cursor: usize,
    model_scroll: ScrollHandle,
    /// The route row whose effort menu is open.
    effort_menu: Option<String>,
    _subscriptions: Vec<Subscription>,
    _deadline: Task<()>,
}

impl EventEmitter<ProfilesEvent> for ProfilesView {}

impl ProfilesView {
    pub fn new(
        cwd: PathBuf,
        models: Vec<ModelChoice>,
        session: Option<Entity<SessionView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(cwd, None, models, session, window, cx)
    }

    /// [`Self::new`] on homes already resolved, instead of this machine's.
    #[cfg(test)]
    pub(super) fn with_env(
        env: Env,
        models: Vec<ModelChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(env.cwd.clone(), Some(env), models, None, window, cx)
    }

    fn build(
        cwd: PathBuf,
        env: Option<Env>,
        models: Vec<ModelChoice>,
        session: Option<Entity<SessionView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder(t("profile-name")));
        let custom_input = cx.new(|cx| InputState::new(window, cx).placeholder("provider/model"));
        let model_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("Search models or providers…")));
        let weak = cx.entity().downgrade();
        let mut subscriptions = vec![
            cx.subscribe(&model_search, |this, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    this.model_cursor = 0;
                    this.model_scroll.scroll_to_item(0);
                    cx.notify();
                }
            }),
            // ↑/↓/Enter/Esc in the open picker beat its focused search field
            // and the workspace's Esc, which would close the whole screen.
            cx.intercept_keystrokes(move |event, window, cx| {
                let consumed = weak
                    .update(cx, |this, cx| {
                        this.model_menu_key(&event.keystroke, window, cx)
                    })
                    .unwrap_or(false);
                if consumed {
                    cx.stop_propagation();
                }
            }),
            cx.subscribe_in(
                &name_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit_name(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &custom_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit_custom(window, cx);
                    }
                },
            ),
        ];
        if let Some(session) = &session {
            subscriptions.push(cx.observe(session, |this, _, cx| this.session_changed(cx)));
        }
        let in_session = session
            .as_ref()
            .and_then(|s| s.read(cx).session_profile().map(str::to_string));
        let mut this = Self {
            env,
            cwd,
            session,
            backend: Backend::Undecided,
            local_loaded: false,
            definitions: None,
            clearing: None,
            seeding: false,
            profiles_moved: false,
            io_jobs: 0,
            models: Rc::new(models),
            loading: true,
            error: None,
            file: ProfilesFile::default(),
            names: Vec::new(),
            pin: None,
            notices: Vec::new(),
            pi_default: None,
            in_session,
            selected: None,
            stored: Routing::default(),
            draft: Routing::default(),
            stored_mode: OrchestratorMode::default(),
            draft_mode: OrchestratorMode::default(),
            stored_controlled: false,
            draft_controlled: false,
            status: None,
            busy: false,
            name_mode: None,
            name_input,
            name_placeholder_lang: language(),
            custom_target: None,
            custom_input,
            confirm: None,
            model_menu: None,
            model_search,
            model_placeholder_lang: language(),
            model_cursor: 0,
            model_scroll: ScrollHandle::new(),
            effort_menu: None,
            _subscriptions: subscriptions,
            _deadline: Task::ready(()),
        };
        this.reload(cx);
        this
    }

    /// Run blocking file work off the UI thread, then apply its result. The
    /// task is detached so a write already under way finishes even if the
    /// screen closes (the result is then dropped).
    fn run_io<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> R + Send + 'static,
        done: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        self.io_jobs += 1;
        self.sync_busy();
        let job = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.io_jobs -= 1;
                this.sync_busy();
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Busy while a file job runs or a config request is open.
    fn sync_busy(&mut self) {
        let remote = match &self.backend {
            Backend::Rpc(remote) => remote.writing() || remote.loading() || remote.applying(),
            _ => false,
        };
        self.busy = self.io_jobs > 0 || remote;
    }

    /// Re-read the stores, agents and pins; unsaved edits to the shown
    /// profile survive when that profile still exists. Which path reads them
    /// is decided here, once, from what the tab's Shell reports.
    fn reload(&mut self, cx: &mut Context<Self>) {
        match self.backend {
            Backend::Legacy => return self.reload_files(cx),
            Backend::Rpc(_) => return self.reload_rpc(cx),
            Backend::Undecided => {}
        }
        let support = match &self.session {
            Some(session) => session.read(cx).config_support(),
            None => ConfigSupport::Legacy,
        };
        match support {
            ConfigSupport::Legacy => {
                self.backend = Backend::Legacy;
                self.reload_files(cx);
            }
            ConfigSupport::Rpc => {
                self.backend = Backend::Rpc(Box::new(Remote::new()));
                self.reload_rpc(cx);
            }
            ConfigSupport::NotReady => {
                self.loading = true;
                self.error = None;
                self._deadline = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SUPPORT_DEADLINE).await;
                    let _ = this.update(cx, |this, cx| {
                        if matches!(this.backend, Backend::Undecided) {
                            this.loading = false;
                            this.error = Some(
                                "Gentle Shell has not reported yet whether it serves its configuration to Desktop. Retry once the tab has finished starting."
                                    .into(),
                            );
                            cx.notify();
                        }
                    });
                });
            }
            ConfigSupport::Unavailable => {
                self.loading = false;
                self.error = Some(
                    "Gentle Desktop's channel failed in this tab, so Profiles cannot tell whether Gentle Shell owns the configuration. Restart the tab's Gentle Shell, then open Profiles again."
                        .into(),
                );
            }
        }
        cx.notify();
    }

    /// Whether this screen edits `session`'s profiles.
    pub(crate) fn serves(&self, session: &Entity<SessionView>) -> bool {
        self.session.as_ref() == Some(session)
    }

    /// The models `session` offers now, in the order its picker shows them.
    pub fn session_models(session: &Entity<SessionView>, cx: &App) -> Vec<ModelChoice> {
        session
            .read(cx)
            .model_choices()
            .into_iter()
            .map(|(provider, id, name, reasoning)| ModelChoice {
                provider,
                id,
                name,
                reasoning,
            })
            .collect()
    }

    /// The route ids of the models the screen offers, in order.
    #[cfg(test)]
    pub(crate) fn model_ids(&self) -> Vec<String> {
        self.models.iter().map(ModelChoice::route_id).collect()
    }

    /// The tab's session changed: follow its profile binding, decide the
    /// path once its Shell has said, and on the RPC path take the answers and
    /// store changes meant for the screen.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let in_session = session.read(cx).session_profile().map(str::to_string);
        if in_session != self.in_session {
            self.in_session = in_session;
            cx.notify();
        }
        // The tab's backend answers `get_available_models` after the screen
        // opened (a fresh start, or a reload after connecting a provider).
        let models = Self::session_models(&session, cx);
        if *self.models != models {
            self.models = Rc::new(models);
            cx.notify();
        }
        match self.backend {
            Backend::Legacy => {}
            Backend::Undecided => {
                if session.read(cx).config_support() != ConfigSupport::NotReady {
                    self.reload(cx);
                }
            }
            Backend::Rpc(_) => {
                let (outcomes, changes) = session.update(cx, |session, _| {
                    (
                        session.take_config_outcomes(),
                        session.take_config_changes(),
                    )
                });
                for (ticket, outcome) in outcomes {
                    if self.clearing == Some(ticket) {
                        self.clearing = None;
                        self.binding_cleared(outcome);
                    } else {
                        self.land(ticket, outcome, cx);
                    }
                }
                self.take_definitions(&session, cx);
                if !changes.is_empty() {
                    // A `config_changed` (or a gap) reloads what moved.
                    let read = self.with_remote(cx, |remote, port| remote.changed(port, &changes));
                    if let Some(Err(failure)) = read {
                        self.say(failure.text(), Tone::Bad);
                    }
                }
                self.sync_busy();
                cx.notify();
            }
        }
    }

    /// Run `f` with the RPC stores and the tab's session as their port; `None`
    /// off the RPC path.
    fn with_remote<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Remote<Then>, &mut dyn ConfigPort) -> R,
    ) -> Option<R> {
        let session = self.session.clone()?;
        let Backend::Rpc(remote) = &mut self.backend else {
            return None;
        };
        let mut port = SessionPort {
            session: &session,
            cx,
        };
        Some(f(remote, &mut port))
    }

    fn remote(&self) -> Option<&Remote<Then>> {
        match &self.backend {
            Backend::Rpc(remote) => Some(remote),
            _ => None,
        }
    }

    fn is_rpc(&self) -> bool {
        matches!(self.backend, Backend::Rpc(_))
    }

    /// Whether Make default and Use in this session are Gentle Shell's own
    /// actions (`apply_profile`). Only on the RPC path: a Shell that does not
    /// serve its config cannot apply it either.
    fn shell_applies(&self, cx: &App) -> bool {
        self.is_rpc()
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.read(cx).profile_apply_supported())
    }

    /// Read every store over RPC, and the agent names and Pi's default
    /// (neither is a config store).
    fn reload_rpc(&mut self, cx: &mut Context<Self>) {
        self.reread(&SCREEN_STORES, cx);
        self.read_agents(true, cx);
    }

    /// The agent names (when `full`) and Pi's default orchestrator: Gentle
    /// Shell's `list_agent_definitions` where it advertises it, else the
    /// agent files and Pi's `settings.json`, as before.
    fn read_agents(&mut self, full: bool, cx: &mut Context<Self>) {
        if let Some(session) = self.session.clone()
            && session
                .read(cx)
                .read_support(DesktopMethod::ListAgentDefinitions)
                == ReadSupport::Rpc
            && let Ok(ticket) = session.update(cx, |session, cx| {
                session.read(ReadRequest::AgentDefinitions, cx)
            })
        {
            self.definitions = Some((ticket, full));
            return;
        }
        self.read_agent_files(full, cx);
    }

    fn read_agent_files(&mut self, full: bool, cx: &mut Context<Self>) {
        let env = self.env.clone();
        let cwd = self.cwd.clone();
        self.run_io(
            cx,
            move || {
                let env = env.unwrap_or_else(|| Env::resolve(cwd));
                let names = full.then(|| assignment_names(&discover_agents(&env)));
                let pi_default = read_orchestrator_settings(&env.settings_path());
                (env, names, pi_default)
            },
            |this, (env, names, pi_default), cx| this.agents_read(env, names, pi_default, cx),
        );
    }

    /// Gentle Shell answered `list_agent_definitions`: its agents (joined
    /// with the roots an older Shell's read does not cover, see
    /// [`reported_names`]) and its default orchestrator. A failed read takes
    /// the files instead, as an older Shell would.
    fn take_definitions(&mut self, session: &Entity<SessionView>, cx: &mut Context<Self>) {
        let Some((ticket, full)) = self.definitions else {
            return;
        };
        let Some(outcome) = session.update(cx, |session, _| session.take_read(ticket)) else {
            return;
        };
        self.definitions = None;
        let ReadOutcome::AgentDefinitions(definitions) = outcome else {
            return self.read_agent_files(full, cx);
        };
        let pi_default = orchestrator_route(&definitions.default_orchestrator);
        if !full {
            self.pi_default = pi_default;
            return;
        }
        let env = self.env.clone();
        let cwd = self.cwd.clone();
        self.run_io(
            cx,
            move || {
                let env = env.unwrap_or_else(|| Env::resolve(cwd));
                let names = reported_names(&definitions, &env);
                (env, Some(names), pi_default)
            },
            |this, (env, names, pi_default), cx| this.agents_read(env, names, pi_default, cx),
        );
    }

    fn agents_read(
        &mut self,
        env: Env,
        names: Option<Vec<String>>,
        pi_default: Option<RouteEntry>,
        cx: &mut Context<Self>,
    ) {
        self.env = Some(env);
        self.pi_default = pi_default;
        if let Some(names) = names {
            self.names = names;
            self.local_loaded = true;
            self.adopt_rpc(true, cx);
        }
    }

    /// Ask for `stores` again over RPC.
    fn reread(&mut self, stores: &[ConfigStore], cx: &mut Context<Self>) {
        let read = self.with_remote(cx, |remote, port| remote.read(port, stores));
        match read {
            Some(Err(failure)) if failure.is_legacy() => self.fall_back_to_files(&failure, cx),
            Some(Err(failure)) => {
                if self.loading {
                    self.loading = false;
                    self.error = Some(profile_msg!(
                        "Cannot open agent profiles: {error}",
                        error = failure.text()
                    ));
                } else {
                    self.say(failure.text(), Tone::Bad);
                }
            }
            _ => {}
        }
        self.sync_busy();
        cx.notify();
    }

    /// Send one store write over RPC; `then` runs once it lands. Nothing is
    /// written to a file here, whatever the answer. Whether it went out.
    fn rpc_write(
        &mut self,
        write: ConfigWrite,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut ProfilesView, &SetConfigResult, &mut Context<ProfilesView>) + 'static,
    ) -> bool {
        let then: Then = Box::new(then);
        let sent = self.with_remote(cx, |remote, port| remote.write(port, write, then));
        match &sent {
            Some(Err(failure)) if failure.is_legacy() => self.fall_back_to_files(failure, cx),
            Some(Err(failure)) => self.say(
                profile_msg!("Not saved: {error}", error = failure.text()),
                Tone::Bad,
            ),
            _ => {}
        }
        self.sync_busy();
        cx.notify();
        matches!(sent, Some(Ok(_)))
    }

    /// One config ticket was answered.
    fn land(&mut self, ticket: ConfigTicket, outcome: ConfigOutcome, cx: &mut Context<Self>) {
        let Some(landed) = self.with_remote(cx, |remote, port| remote.land(port, ticket, outcome))
        else {
            return;
        };
        match landed {
            Landed::Ignored => {}
            Landed::Read(store) | Landed::Refreshed(store) => {
                self.adopt_rpc(store == ConfigStore::Profiles, cx);
            }
            Landed::ReadFailed(store, failure) => {
                // While loading, the load says it; afterwards the last good
                // state stays shown and the failure is said once.
                if !self.loading {
                    self.say(
                        profile_msg!(
                            "The {store} store could not be re-read: {error}",
                            store = store.to_string(),
                            error = failure.text()
                        ),
                        Tone::Bad,
                    );
                }
                self.adopt_rpc(store == ConfigStore::Profiles, cx);
            }
            Landed::Written(then, result) => {
                then(self, &result, cx);
                cx.emit(ProfilesEvent::Changed);
                self.adopt_rpc(false, cx);
            }
            Landed::Conflict(_, store) => {
                self.seeding = false;
                self.say(
                    profile_msg!("Not saved: the {store} store changed in Gentle Shell since Profiles read it. Nothing was overwritten; the latest is being read now, and your unsaved edits stay so you can review them and save again.", store = store.to_string()),
                    Tone::Bad,
                );
            }
            Landed::Busy(_, store) => {
                if std::mem::take(&mut self.seeding) {
                    self.loading = false;
                    self.error = Some(
                        "Could not create the profiles store: Gentle Shell is applying a profile right now. Open Profiles again once it finishes."
                            .into(),
                    );
                } else {
                    self.say(
                        profile_msg!("Not saved: Gentle Shell is applying a profile right now, so the {store} store was not written. Your unsaved edits stay; save again once the apply finishes.", store = store.to_string()),
                        Tone::Bad,
                    );
                }
            }
            Landed::Rejected(_, failure) => {
                if std::mem::take(&mut self.seeding) {
                    self.loading = false;
                    self.error = Some(profile_msg!(
                        "Could not create the profiles store: {error}",
                        error = failure.text()
                    ));
                } else {
                    self.say(
                        profile_msg!("Not saved: {error}", error = failure.text()),
                        Tone::Bad,
                    );
                }
            }
            Landed::Legacy(failure) => self.fall_back_to_files(&failure, cx),
            Landed::Applied(request, result) => self.apply_answered(request, result, cx),
            // A timeout or a restart abandons the wait, not Shell's apply: it may
            // still finish, so the outcome is unknown rather than "not applied".
            Landed::ApplyFailed(request, failure) => {
                let key = if matches!(failure, ConfigFailure::Timeout | ConfigFailure::Dropped) {
                    "\"{name}\" is not confirmed: {error}"
                } else {
                    "\"{name}\" was not applied: {error}"
                };
                self.say(
                    profile_msg!(key, name = request.profile, error = failure.text()),
                    Tone::Bad,
                );
            }
        }
        self.sync_busy();
    }

    /// The Shell confirmed it lacks the config methods: forget the open
    /// tickets and edit the files directly from here on.
    fn fall_back_to_files(&mut self, failure: &ConfigFailure, cx: &mut Context<Self>) {
        if let Backend::Rpc(remote) = &mut self.backend {
            remote.forget();
        }
        self.backend = Backend::Legacy;
        self.seeding = false;
        self.say(
            profile_msg!("{error} Profiles edits the files directly from here on; a change Gentle Shell had not confirmed was not saved, so check it and save again.", error = failure.text()),
            Tone::Info,
        );
        self.reload_files(cx);
    }

    /// Show the stores last read over RPC once every read has landed.
    /// `full` re-selects like a reload (the `profiles` store moved); otherwise
    /// only the pin and the notes follow. A `profiles` read that lands while
    /// other stores are still in flight is remembered, so the batch that ends
    /// last still re-selects (Make default re-reads five stores at once).
    fn adopt_rpc(&mut self, full: bool, cx: &mut Context<Self>) {
        self.profiles_moved |= full;
        let Some(loading) = self.remote().map(|remote| remote.loading()) else {
            return;
        };
        if loading || !self.local_loaded {
            return;
        }
        let full = std::mem::take(&mut self.profiles_moved);
        let Some(remote) = self.remote() else { return };
        match rpc_load(remote) {
            Err(error) => {
                if full || self.loading {
                    self.loading = false;
                    self.error = Some(error);
                }
            }
            Ok(RpcLoad::Seed(file)) => {
                if self.seeding {
                    return;
                }
                match profiles_write(&file) {
                    Err(error) => {
                        self.loading = false;
                        self.error = Some(profile_msg!(
                            "Could not create the profiles store: {error}",
                            error = error
                        ));
                    }
                    Ok(write) => {
                        self.seeding = true;
                        let sent = self.rpc_write(write, cx, |this, _, _| {
                            this.seeding = false;
                            this.say(
                                "Seeded the \"current\" profile in the profiles store from the routing currently in effect.",
                                Tone::Info,
                            );
                        });
                        if !sent && self.is_rpc() {
                            self.seeding = false;
                            self.loading = false;
                            self.error = Some(
                                "Could not create the profiles store; Gentle Shell did not take the request."
                                    .into(),
                            );
                        }
                    }
                }
            }
            Ok(RpcLoad::Ready { file, pin, notices }) => {
                if full || self.loading {
                    let loaded = Loaded {
                        file,
                        names: self.names.clone(),
                        pin,
                        notices,
                        pi_default: self.pi_default.clone(),
                        status: None,
                    };
                    self.apply_loaded(loaded, cx);
                } else {
                    self.pin = pin;
                    self.notices = notices;
                }
            }
        }
        cx.notify();
    }

    /// Re-read the store, agents and pins from the files.
    fn reload_files(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        let cwd = self.cwd.clone();
        self.run_io(
            cx,
            move || {
                let env = env.unwrap_or_else(|| Env::resolve(cwd));
                let loaded = load_screen(&env);
                (env, loaded)
            },
            |this, (env, loaded), cx| {
                this.env = Some(env);
                match loaded {
                    Err(error) => {
                        this.loading = false;
                        this.error = Some(error);
                    }
                    Ok(loaded) => this.apply_loaded(loaded, cx),
                }
            },
        );
    }

    /// Show what a load read, from either path. The shown profile stays
    /// selected when it still exists, and its unsaved edits survive against
    /// the fresh store.
    fn apply_loaded(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        self.loading = false;
        self.error = None;
        let dirty = self.change_count() > 0;
        let pin_winner = evaluate_pin(loaded.pin.as_ref(), &loaded.file)
            .winner
            .map(|w| w.1);
        self.file = loaded.file;
        self.names = loaded.names;
        self.pin = loaded.pin;
        self.notices = loaded.notices;
        self.pi_default = loaded.pi_default;
        if let Some(status) = loaded.status {
            self.say(status, Tone::Info);
            cx.emit(ProfilesEvent::Changed);
        }
        let keep = self.selected.clone().filter(|s| self.file.has(s));
        let target = keep
            .clone()
            .or(pin_winner)
            .or_else(|| self.file.active.clone().filter(|a| self.file.has(a)))
            .or_else(|| self.file.names().next().map(str::to_string));
        let keep_draft = dirty && keep.is_some() && keep == target;
        self.select(target, keep_draft);
    }

    fn select(&mut self, name: Option<String>, keep_draft: bool) {
        self.stored = name
            .as_deref()
            .and_then(|n| self.file.get(n))
            .cloned()
            .unwrap_or_default();
        self.stored_mode = name
            .as_deref()
            .map(|n| self.file.orchestrator_mode(n))
            .unwrap_or_default();
        self.stored_controlled = name
            .as_deref()
            .is_some_and(|n| self.file.controlled_engineering(n));
        if !keep_draft {
            self.draft = self.stored.clone();
            self.draft_mode = self.stored_mode;
            self.draft_controlled = self.stored_controlled;
        }
        self.selected = name;
        self.custom_target = None;
    }

    fn say(&mut self, message: impl Into<ProfileText>, tone: Tone) {
        self.status = Some((message.into(), tone));
    }

    fn pin_winner(&self) -> Option<String> {
        evaluate_pin(self.pin.as_ref(), &self.file)
            .winner
            .map(|w| w.1)
    }

    fn catalog_model(&self, model: &str) -> Option<&ModelChoice> {
        self.models.iter().find(|m| m.route_id() == model)
    }

    fn fast_capable(&self, model: Option<&str>) -> bool {
        model
            .and_then(|m| self.catalog_model(m))
            .is_some_and(ModelChoice::supports_fast)
    }

    /// The levels a model supports: a catalog model without reasoning offers
    /// only `off`; reasoning or unknown models offer every level.
    fn supported_levels(&self, model: Option<&str>) -> Option<Vec<&'static str>> {
        let choice = self.catalog_model(model?)?;
        (!choice.reasoning).then(|| vec!["off"])
    }

    fn row_keys(&self) -> Vec<String> {
        let mut keys = vec![ORCHESTRATOR.to_string()];
        keys.extend(self.names.iter().cloned());
        keys
    }

    fn change_count(&self) -> usize {
        let routes: usize = self
            .row_keys()
            .iter()
            .map(|key| {
                let (d, s) = (self.draft.get(key), self.stored.get(key));
                let field = |f: fn(&RouteEntry) -> &Option<String>| {
                    d.and_then(|e| f(e).as_ref()) != s.and_then(|e| f(e).as_ref())
                };
                usize::from(field(|e| &e.model))
                    + usize::from(field(|e| &e.thinking))
                    + usize::from(field(|e| &e.tier))
            })
            .sum();
        routes
            + usize::from(self.draft_mode != self.stored_mode)
            + usize::from(self.draft_controlled != self.stored_controlled)
    }

    fn target_keys(&self, key: &str) -> Vec<String> {
        if key == ALL_ROW {
            self.names.clone()
        } else {
            vec![key.to_string()]
        }
    }

    fn row_label(key: &str) -> ProfileText {
        match key {
            ORCHESTRATOR => "the orchestrator".into(),
            ALL_ROW => "every agent".into(),
            other => other.to_owned().into(),
        }
    }
}
