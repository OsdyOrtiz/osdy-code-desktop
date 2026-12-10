//! `get_profiles` and `profile_action` for the phone (docs/remote-protocol.md,
//! Model profiles): the agent's Profiles screen, run without being shown.
//! Each request opens the screen on the agent's tab, waits for it to load,
//! presses the same buttons with the same checks, waits for what they wrote
//! to land, and answers with the screen's status line and state. Nothing is
//! confirmed for the phone: a confirmation the screen would show comes back
//! as `confirm`, and only `op: "confirm"` with its token goes on.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gentle_core::profiles::{ORCHESTRATOR, PROFILE_EXPORT_FILE, parse_profile_export};
use gentle_core::remote::profiles::{
    ALL_AGENTS, Action, ActionDone, Edit, Export, Profiles, ScreenState,
};
use gentle_core::remote::protocol::ErrorCode;
use gentle_core::remote::review::Confirm as ConfirmText;
use gpui_kit::*;

use super::draft::custom_model;
use super::{ALL_ROW, Confirm, NameMode, ProfileText, ProfilesView, Tone, forward_to_session};
use crate::features::session::SessionView;
use crate::shared::i18n::language;

/// How long a request waits for the screen to load or to finish.
const DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(50);

type Failure = (ErrorCode, String);

pub(crate) enum RemoteReply {
    State(Box<Profiles>),
    Done(Box<ActionDone>),
}

/// What the phone's profile requests share across connections.
#[derive(Default)]
struct RemoteProfiles {
    /// Sessions with a request running: one at a time, since every open
    /// screen takes the session's config answers.
    running: HashSet<EntityId>,
    /// The latest confirmation the phone was asked, for its session.
    pending: Option<Pending>,
    issued: u64,
}

struct Pending {
    token: String,
    session: EntityId,
    confirm: Confirm,
}

impl Global for RemoteProfiles {}

fn bad(message: impl Into<String>) -> Failure {
    (ErrorCode::BadRequest, message.into())
}

/// Run `action` (`None` reads) on `session`'s profiles. `overlay` is the
/// Profiles screen open on the desktop, if any: a read follows it, and an
/// action waits for it to close rather than race it for the session.
pub(crate) fn remote_request(
    session: Entity<SessionView>,
    overlay: Option<Entity<ProfilesView>>,
    action: Option<Action>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<RemoteReply, Failure>> {
    if let Some(view) = overlay.filter(|view| view.read(cx).serves(&session)) {
        if action.is_some() {
            return Task::ready(Err((
                ErrorCode::NotReady,
                "Profiles is open on the desktop for this agent's tab; use it there or close it first".into(),
            )));
        }
        return cx.spawn(async move |cx| {
            settle(&view, cx).await?;
            Ok(RemoteReply::State(Box::new(
                view.read_with(cx, |view, _| view.remote_state()),
            )))
        });
    }
    let id = session.entity_id();
    if !cx.default_global::<RemoteProfiles>().running.insert(id) {
        return Task::ready(Err((
            ErrorCode::NotReady,
            "Another profiles request is running for this agent".into(),
        )));
    }
    let cwd = session.read(cx).cwd().clone();
    let models = ProfilesView::session_models(&session, cx);
    let view = cx.new(|cx| ProfilesView::new(cwd, models, Some(session.clone()), window, cx));
    let forward = cx.subscribe(&view, move |_, event, cx| {
        forward_to_session(&session, event, cx);
    });
    cx.spawn(async move |cx| {
        let reply = run(&view, id, action, cx).await;
        drop(forward);
        cx.update(|cx| cx.default_global::<RemoteProfiles>().running.remove(&id));
        reply
    })
}

async fn run(
    view: &Entity<ProfilesView>,
    session: EntityId,
    action: Option<Action>,
    cx: &mut AsyncApp,
) -> Result<RemoteReply, Failure> {
    settle(view, cx).await?;
    let Some(action) = action else {
        return Ok(RemoteReply::State(Box::new(
            view.read_with(cx, |view, _| view.remote_state()),
        )));
    };
    let export = view.update(cx, |view, cx| view.remote_start(action, session, cx))?;
    settle(view, cx).await?;
    view.update(cx, |view, cx| view.remote_finish(export, session, cx))
        .map(|done| RemoteReply::Done(Box::new(done)))
}

/// Wait until the screen loaded and nothing it started is still open; a
/// screen that could not load says why.
async fn settle(view: &Entity<ProfilesView>, cx: &mut AsyncApp) -> Result<(), Failure> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let (idle, error) = view.read_with(cx, |view, _| {
            (
                view.remote_idle(),
                view.error.as_ref().map(ProfileText::render),
            )
        });
        if let Some(error) = error {
            return Err((ErrorCode::NotReady, error));
        }
        if idle {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err((
                ErrorCode::NotReady,
                "Profiles did not finish in time; read get_profiles again".into(),
            ));
        }
        cx.background_executor().timer(POLL).await;
    }
}

impl ProfilesView {
    fn remote_idle(&self) -> bool {
        !self.loading
            && !self.busy
            && !self.seeding
            && self.clearing.is_none()
            && self.definitions.is_none()
    }

    fn remote_state(&self) -> Profiles {
        let language = language();
        Profiles::snapshot(ScreenState {
            file: &self.file,
            agents: &self.names,
            models: &self.models,
            session: self.in_session.as_deref(),
            pin: self.pin.as_ref(),
            shown: self.selected.as_deref(),
            pi_default: self.pi_default.as_ref(),
            notices: self
                .notices
                .iter()
                .map(|note| note.render_in(language))
                .collect(),
            language,
        })
    }

    /// The screen's status line as a failure when it went wrong.
    fn remote_refused(&self) -> Result<(), Failure> {
        match &self.status {
            Some((text, Tone::Bad)) => Err(bad(text.render())),
            _ => Ok(()),
        }
    }

    /// Start `action` as the screen's buttons do, on the saved profile it
    /// names. An export answers its text at once.
    fn remote_start(
        &mut self,
        action: Action,
        session: EntityId,
        cx: &mut Context<Self>,
    ) -> Result<Option<Export>, Failure> {
        self.status = None;
        if let Some(profile) = action.profile() {
            if !self.file.has(profile) {
                return Err((ErrorCode::NotFound, format!("No profile {profile}")));
            }
            self.select(Some(profile.to_string()), false);
        }
        match action {
            Action::Create { name } => self.apply_name(NameMode::New, name.trim().into(), cx),
            Action::Duplicate { name, .. } => self.apply_name(
                NameMode::Duplicate,
                name.unwrap_or_default().trim().into(),
                cx,
            ),
            Action::Rename { name, .. } => {
                self.apply_name(NameMode::Rename, name.trim().into(), cx)
            }
            Action::Delete { .. } => {
                self.request_delete(cx);
                // The phone asked its user already; the rules held.
                if matches!(self.confirm, Some(Confirm::Delete(_))) {
                    self.accept_confirm(cx);
                }
            }
            Action::Save { edits, .. } => {
                for edit in edits {
                    self.remote_edit(edit, cx)?;
                }
                self.save(cx);
            }
            Action::UseInSession { .. } => self.use_in_session(cx),
            Action::MakeDefault { .. } => self.request_make_default(cx),
            Action::UseInRepository { .. } => self.toggle_repo_pin(cx),
            Action::Publish { .. } => self.publish(cx),
            Action::Unlink => self.clear_session(cx),
            Action::Export { profile } => {
                return match self.exported(&profile) {
                    Some(Ok(text)) => Ok(Some(Export {
                        file_name: PROFILE_EXPORT_FILE.into(),
                        text,
                    })),
                    Some(Err(error)) => Err(bad(error.render())),
                    None => Err((ErrorCode::NotFound, format!("No profile {profile}"))),
                };
            }
            Action::Import { text } => match parse_profile_export(&text) {
                None => {
                    return Err(bad(
                        "The text is not a profile export (gentle-pi.agent_model_profile)",
                    ));
                }
                Some(export) if self.file.has(&export.name) => {
                    self.confirm = Some(Confirm::ReplaceImport(export));
                }
                Some(export) => self.add_import(export, cx),
            },
            Action::Confirm { token } => {
                let store = cx.default_global::<RemoteProfiles>();
                if !store
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.token == token && pending.session == session)
                {
                    return Err(bad(
                        "Unknown or stale confirmation token; start the action again",
                    ));
                }
                let pending = store.pending.take().expect("checked above");
                self.confirm = Some(pending.confirm);
                self.accept_confirm(cx);
            }
        }
        self.remote_refused().map(|()| None)
    }

    /// One table edit, checked as the table offers it: a row it shows, a
    /// model from its picker or a valid custom id, an effort its menu lists.
    fn remote_edit(&mut self, edit: Edit, cx: &mut Context<Self>) -> Result<(), Failure> {
        match edit {
            Edit::Model { row, model } => {
                let key = self.remote_row(&row)?;
                let model = match model {
                    None => None,
                    Some(model) if self.catalog_model(&model).is_some() => Some(model),
                    Some(model) => Some(custom_model(&model).map_err(|e| bad(e.render()))?),
                };
                self.set_model(&key, model, cx);
            }
            Edit::Thinking { row, level } => {
                let key = self.remote_row(&row)?;
                if let Some(level) = &level {
                    if key == ORCHESTRATOR
                        && self
                            .draft
                            .get(&key)
                            .and_then(|e| e.model.as_ref())
                            .is_none()
                    {
                        return Err(bad(
                            "The orchestrator's effort follows its model until the profile routes one",
                        ));
                    }
                    if self
                        .effort_supported(&key)
                        .is_some_and(|levels| !levels.contains(&level.as_str()))
                    {
                        return Err(bad(format!("{row} does not offer the effort {level}")));
                    }
                }
                self.set_thinking(&key, level, cx);
            }
            Edit::Tier { row, fast } => {
                let key = self.remote_row(&row)?;
                if key == ALL_ROW {
                    return Err(bad("The service tier is set one row at a time"));
                }
                let want = if fast { "fast" } else { "standard" };
                // The screen's toggle goes Fast first, then Standard.
                for _ in 0..2 {
                    let Some(entry) = self.draft.get(&key) else {
                        return Err(bad(format!("{row} routes no model, so it has no tier")));
                    };
                    if entry.tier.as_deref() == Some(want) {
                        break;
                    }
                    self.toggle_tier(&key, cx);
                    self.remote_refused()?;
                }
            }
            Edit::AllFast => self.all_fast(cx),
            Edit::Mode(mode) => self.draft_mode = mode,
            Edit::ControlledEngineering(enabled) => self.draft_controlled = enabled,
        }
        self.remote_refused()
    }

    fn remote_row(&self, row: &str) -> Result<String, Failure> {
        if row == ALL_AGENTS {
            Ok(ALL_ROW.into())
        } else if row == ORCHESTRATOR || self.names.iter().any(|name| name == row) {
            Ok(row.into())
        } else {
            Err(bad(format!("Unknown row {row}")))
        }
    }

    /// The answer once the started action settled: the confirmation the
    /// screen asks (kept for `op: "confirm"`), or its status line.
    fn remote_finish(
        &mut self,
        export: Option<Export>,
        session: EntityId,
        cx: &mut Context<Self>,
    ) -> Result<ActionDone, Failure> {
        if let Some((title, lines)) = self.confirm_copy()
            && let Some(confirm) = self.confirm.take()
        {
            let store = cx.default_global::<RemoteProfiles>();
            store.issued += 1;
            let token = format!("p{}", store.issued);
            store.pending = Some(Pending {
                token: token.clone(),
                session,
                confirm,
            });
            return Ok(ActionDone {
                state: self.remote_state(),
                message: None,
                confirm: Some(ConfirmText::new(&title, &lines.join("\n"), token)),
                export: None,
            });
        }
        self.remote_refused()?;
        Ok(ActionDone {
            state: self.remote_state(),
            message: self.status.as_ref().map(|(text, _)| text.render()),
            confirm: None,
            export,
        })
    }
}

#[cfg(test)]
mod tests;
