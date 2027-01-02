//! What the assistant remembers between chats: its two tools and the notes a
//! chat starts with. Its process doesn't reach Engram; the app does, and shows
//! each note it saves with a way to undo it.

use std::path::{Path, PathBuf};

use gentle_core::engram::MemoryTarget;
use gentle_core::sql::agent::memory::{
    self as rules, About, Linked, PROJECT, Place, Recall, Remember, Shared, is_full,
};
use gentle_core::sql::connection::Connection;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::{AgentEvent, DatabaseAgent, desk};
use crate::features::memory::client::Engram;
use crate::features::memory::notes::{self, Draft, Saved, Unsaved};
use crate::shared::i18n::t;
use crate::shared::{themes, ui};

/// In the app's settings file: `{"memory": false}` once it is turned off.
const SETTING: &str = "databaseAssistant";
const OFF: &str = "The person turned your memory off.";
const FULL: &str = "There is no room for another note of that kind. Nothing was saved. Correct one that is there, with its topic, or tell the person that they can delete some in Memory.";
const NOWHERE: &str =
    "No database is shown, so there is none to save a note of. Nothing was saved.";
const UNREAD: &str = "Call db_screen first: the note would be of the database that is shown, and you haven't read which one it is. Nothing was saved.";
const MOVED: &str = "Another connection or database is shown now, or another project was chosen. Call db_recall again.";
const CLOSED: &str = "The Database screen was closed.";
const UNREADABLE: &str = "This conversation couldn't be read, so it isn't known whether the note has shared data. Nothing was saved.";

#[derive(Default)]
pub(super) struct Memory {
    off: bool,
    /// Why there is none, as the last time it was asked.
    trouble: Option<&'static str>,
    /// Everything shared that was sent in this chat, also what isn't any more.
    pub(super) shared: Shared,
    cards: Vec<Card>,
    next: usize,
    _check: Option<Task<()>>,
}

/// A note that was saved here.
struct Card {
    id: usize,
    topic: String,
    text: String,
    /// The connection and the database it is of.
    place: Option<Place>,
    state: State,
}

enum State {
    Saved(Saved),
    Undoing(Saved),
    Undone {
        replaced: bool,
    },
    NotUndone(Saved, &'static str),
    /// Engram stopped answering while it was saved.
    Unknown,
}

fn settings(data: &Path) -> PathBuf {
    data.join("settings.json")
}

impl Memory {
    pub(super) fn new(data: Option<&Path>) -> Self {
        let saved = data.and_then(|data| themes::read_key(&settings(data), SETTING));
        Self {
            off: saved.is_some_and(|saved| saved["memory"] == false),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn is_off_for_test(&self) -> bool {
        self.off
    }

    /// For another chat.
    pub(super) fn clear(&mut self) {
        *self = Self {
            off: self.off,
            next: self.next,
            ..Self::default()
        };
    }
}

/// Where the notes of a connection's `database` go: of that connection, while
/// it goes to the same server.
pub(super) fn place(connection: &Connection, database: &str) -> Place {
    let parts = [&connection.id, &connection.server, database];
    let digest = Sha256::digest(json!(parts).to_string());
    let id = digest.iter().take(16).map(|byte| format!("{byte:02x}"));
    Place {
        id: id.collect(),
        connection: connection.title().to_owned(),
        database: database.to_owned(),
    }
}

/// An answer that is the same whatever the person does meanwhile.
type Answer = Task<Result<String, String>>;

impl DatabaseAgent {
    fn hear(&mut self, trouble: Option<&'static str>, cx: &mut Context<Self>) {
        if self.memory.trouble != trouble {
            self.memory.trouble = trouble;
            cx.notify();
        }
    }

    /// Whether Engram answers, for the card to say so.
    pub(super) fn check_memory(&mut self, cx: &mut Context<Self>) {
        if self.memory.off {
            return;
        }
        let engram = Engram::of(cx);
        let found = cx.background_spawn(async move { notes::check(&engram) });
        self.memory._check = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| this.hear(found.err(), cx));
        }));
    }

    pub(super) fn turn_memory(&mut self, cx: &mut Context<Self>) {
        self.memory.off = !self.memory.off;
        if let Some(data) = &self.data {
            let setting = json!({ "memory": !self.memory.off });
            if let Err(error) = themes::write_key(&settings(data), SETTING, setting) {
                let text = t("The choice wasn't saved: {error}");
                cx.emit(AgentEvent::Notice {
                    level: gentle_core::transcript::NoticeLevel::Warning,
                    message: text.replace("{error}", &error.to_string()),
                });
            }
        }
        self.memory.trouble = None;
        self.check_memory(cx);
        cx.notify();
    }

    /// The notes a chat starts with.
    pub(super) fn start_memory(&mut self, cx: &mut Context<Self>) -> Answer {
        if self.memory.off {
            return Task::ready(Ok(rules::start_without(OFF)));
        }
        let engram = Engram::of(cx);
        let all = cx.background_spawn(async move { notes::read(&engram) });
        cx.spawn(async move |this, cx| {
            let all = all.await;
            // As it is now, not as it was when it was asked.
            let told = this.update(cx, |this, cx| {
                if this.memory.off {
                    return rules::start_without(OFF);
                }
                this.hear(all.as_ref().err().copied(), cx);
                let (place, linked) = this.here(cx);
                match all {
                    Ok(all) => rules::start(&all, place.as_ref(), linked.as_deref()),
                    Err(why) => rules::start_without(why),
                }
            });
            told.map_err(|_| CLOSED.into())
        })
    }

    /// The shown connection's database, and the project chosen for it.
    fn here(&self, cx: &App) -> (Option<Place>, Option<String>) {
        let Some(screen) = self.screen.upgrade() else {
            return (None, None);
        };
        let view = screen.read(cx).view();
        let Some((connection, database)) = desk::place(&view, cx) else {
            return (None, None);
        };
        let linked = connection.memory_project().map(str::to_owned);
        (
            database.map(|database| place(&connection, &database)),
            linked,
        )
    }

    pub(super) fn recall(&mut self, recall: Recall, cx: &mut Context<Self>) -> Answer {
        if self.memory.off {
            return Task::ready(Err(OFF.into()));
        }
        let here = self.here(cx);
        let (place, linked) = here.clone();
        let engram = Engram::of(cx);
        let found = cx.background_spawn(async move {
            let all = notes::read(&engram)?;
            let found: Option<Linked> = (linked.as_deref())
                .map(|project| notes::look_in(&engram, project, recall.search.as_deref()));
            let linked = linked.as_deref().zip(found);
            Ok(recall.answer(&all, place.as_ref(), linked))
        });
        cx.spawn(async move |this, cx| {
            let found: Result<String, &'static str> = found.await;
            let still = this.update(cx, |this, cx| {
                if this.memory.off {
                    return Err(OFF);
                }
                this.hear(found.as_ref().err().copied(), cx);
                (this.here(cx) == here).then_some(()).ok_or(MOVED)
            });
            still.map_err(|_| CLOSED)??;
            found.map_err(|why| format!("You have no memory now. {why}"))
        })
    }

    pub(super) fn remember(&mut self, note: Remember, cx: &mut Context<Self>) -> Answer {
        let of = match self.may_remember(&note, cx) {
            Ok(of) => of,
            Err(why) => return Task::ready(Err(why)),
        };
        let draft = Draft {
            about: note.about,
            title: note.topic.clone(),
            content: note.content(of.as_ref()),
            topic_key: note.topic_key(of.as_ref()).unwrap_or_default(),
        };
        let chat = self.chat.as_ref();
        let past = chat.and_then(|chat| chat.floating.session.read(cx).session_file());
        let folder = self.data.clone().unwrap_or_default().join("database-agent");
        let engram = Engram::of(cx);
        let (about, place, checked) = (note.about, of.clone(), note.clone());
        let no = |why: &str| format!("{why} Nothing was saved.");
        let reading = engram.clone();
        let key = draft.topic_key.clone();
        let read = cx.background_spawn(async move {
            read_past(past.as_deref())?.refuses(&checked)?;
            let all = notes::read(&reading).map_err(no)?;
            let is_there =
                |one: &gentle_core::engram::Observation| one.topic_key.as_deref() == Some(&key);
            if !all.iter().any(is_there) && is_full(&all, about, place.as_ref()) {
                return Err(FULL.to_owned());
            }
            Ok(all)
        });
        let (tell, told) = async_channel::bounded(1);
        // On its own: a note that was saved has its card, even when the chat
        // ends before.
        cx.spawn(async move |this, cx| {
            let saved: Result<Option<Saved>, String> = async {
                let all = read.await?;
                // The person may have turned it off, or gone elsewhere.
                let now = this.update(cx, |this, cx| this.may_remember(&note, cx));
                if now.map_err(|_| no(CLOSED))?? != of {
                    return Err(UNREAD.into());
                }
                let save =
                    cx.background_spawn(async move { notes::save(&engram, &folder, &all, &draft) });
                match save.await {
                    Ok(saved) => Ok(Some(saved)),
                    Err(Unsaved::Unknown) => Ok(None),
                    Err(Unsaved::No(why)) => Err(no(why)),
                }
            }
            .await;
            let answer = saved.map(|saved| {
                let answer = match &saved {
                    Some(saved) if saved.replaced() => "Saved, over the note that had that topic. The person sees it and can undo it.",
                    Some(_) => "Saved. The person sees it and can undo it.",
                    None => "Engram stopped answering: the note may have been saved or not. Don't try again now.",
                };
                let _ = this.update(cx, |this, cx| this.show_card(note, of, saved, cx));
                answer.to_owned()
            });
            let _ = tell.try_send(answer);
        })
        .detach();
        cx.background_spawn(
            async move { (told.recv().await).unwrap_or_else(|_| Err(CLOSED.into())) },
        )
    }

    /// Where the note goes, or why it doesn't.
    fn may_remember(&self, note: &Remember, cx: &App) -> Result<Option<Place>, String> {
        if self.memory.off {
            return Err(format!("{OFF} Nothing was saved."));
        }
        self.memory.shared.refuses(note)?;
        if note.about == About::Preference {
            return Ok(None);
        }
        let of = self.here(cx).0.ok_or(NOWHERE)?;
        let view = (self.screen.upgrade()).map(|screen| screen.read(cx).view());
        let seen = self.chat.as_ref().and_then(|chat| chat.seen.as_ref());
        let same = |view| seen.is_some_and(|seen| seen.is_same_place(view, cx));
        match view.as_ref().is_some_and(same) {
            true => Ok(Some(of)),
            false => Err(UNREAD.into()),
        }
    }

    fn show_card(
        &mut self,
        note: Remember,
        place: Option<Place>,
        saved: Option<Saved>,
        cx: &mut Context<Self>,
    ) {
        self.memory.next += 1;
        self.memory.cards.push(Card {
            id: self.memory.next,
            topic: note.topic,
            text: note.text,
            place,
            state: saved.map_or(State::Unknown, State::Saved),
        });
        cx.notify();
    }

    fn card(&mut self, id: usize) -> Option<&mut Card> {
        self.memory.cards.iter_mut().find(|card| card.id == id)
    }

    fn undo_note(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(card) = self.card(id) else {
            return;
        };
        let (State::Saved(saved) | State::NotUndone(saved, _)) = &card.state else {
            return;
        };
        let saved = saved.clone();
        card.state = State::Undoing(saved.clone());
        let (engram, note) = (Engram::of(cx), saved.clone());
        let undone = cx.background_spawn(async move { notes::undo(&engram, &note) });
        cx.spawn(async move |this, cx| {
            let undone = undone.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(card) = this.card(id) {
                    card.state = match undone {
                        Ok(()) => State::Undone {
                            replaced: saved.replaced(),
                        },
                        Err(why) => State::NotUndone(saved, why),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The notes saved in this chat, the last one first.
    pub(super) fn render_notes(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.memory.cards.is_empty() {
            return None;
        }
        let cards: Vec<_> = (self.memory.cards.iter().rev())
            .map(|card| render_card(card, cx))
            .collect();
        Some(
            v_flex()
                .id("database-agent-notes")
                .flex_none()
                .max_h(rems(240. / 16.))
                .overflow_y_scroll()
                .gap_2()
                .px_3()
                .pb_2()
                .children(cards),
        )
    }

    /// Whether it remembers, and the switch.
    pub(super) fn render_memory(&self, cx: &mut Context<Self>) -> Div {
        let text = match (self.memory.off, self.memory.trouble) {
            (true, _) => t("Its memory is off.").to_owned(),
            (false, Some(why)) => t("It has no memory: {why}").replace("{why}", t(why)),
            (false, None) => t("It keeps decisions and preferences in Engram. Those it uses go to your model's provider.").to_owned(),
        };
        let label = match self.memory.off {
            true => t("Turn memory on"),
            false => t("Turn memory off"),
        };
        h_flex()
            .items_end()
            .gap_1()
            .child(div().flex_1().min_w_0().child(text))
            .child(
                Button::new("database-agent-memory")
                    .debug_selector(|| "database-agent-memory".into())
                    .ghost()
                    .xsmall()
                    .label(label)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_memory(cx))),
            )
    }

    #[cfg(test)]
    pub(super) fn notes_for_test(&self) -> Vec<(String, &'static str)> {
        let cards = self.memory.cards.iter();
        cards
            .map(|card| (card.text.clone(), title(&card.state)))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn trouble_for_test(&self) -> Option<&'static str> {
        self.memory.trouble
    }
}

/// What a conversation shared before it was opened again: what it read stays in
/// its file.
fn read_past(file: Option<&Path>) -> Result<Shared, String> {
    let mut shared = Shared::default();
    if let Some(file) = file {
        match std::fs::read_to_string(file) {
            Ok(text) => shared.read_conversation(&text),
            // Pi makes it with the first answer; until then all is in memory.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(UNREADABLE.into()),
        }
    }
    Ok(shared)
}

fn title(state: &State) -> &'static str {
    match state {
        State::Saved(saved) | State::Undoing(saved) | State::NotUndone(saved, _) => {
            match saved.replaced() {
                true => "Changed in its memory",
                false => "Saved in its memory",
            }
        }
        State::Undone { replaced: true } => "Undone: the note is as it was",
        State::Undone { replaced: false } => "Undone: it isn't kept",
        State::Unknown => "Engram stopped answering: this may have been saved",
    }
}

fn render_card(card: &Card, cx: &mut Context<DatabaseAgent>) -> Div {
    let id = card.id;
    let (undo, memory) = match &card.state {
        State::Saved(saved) | State::NotUndone(saved, _) => (Some(false), Some(Some(saved.id))),
        State::Undoing(saved) => (Some(true), Some(Some(saved.id))),
        State::Undone { .. } => (None, None),
        State::Unknown => (None, Some(None)),
    };
    let whose = match &card.place {
        Some(place) => format!("{} · {}", place.connection, place.database),
        None => t("For any database").into(),
    };
    let small = |text: SharedString, color: Hsla| div().text_xs().text_color(color).child(text);
    let button = |name: &'static str| {
        Button::new((name, id))
            .debug_selector(move || name.into())
            .ghost()
            .xsmall()
    };
    ui::card()
        .debug_selector(|| "database-agent-note".into())
        .flex_none()
        .p_2p5()
        .gap_1()
        .child(
            h_flex()
                .gap_1p5()
                .child(Icon::new(IconName::Brain).xsmall().text_color(ui::petal()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(small(t(title(&card.state)).into(), ui::muted())),
                )
                .child(
                    button("database-agent-note-close")
                        .icon(Icon::new(IconName::X))
                        .tooltip(t("Dismiss"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.memory.cards.retain(|card| card.id != id);
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(ui::fg())
                .child(format!("{}: {}", card.topic, card.text)),
        )
        .when_some(
            match &card.state {
                State::NotUndone(_, why) => Some(*why),
                _ => None,
            },
            |card, why| {
                let text = t("It wasn't undone: {why}").replace("{why}", t(why));
                card.child(small(text.into(), ui::warning()))
            },
        )
        .child(
            h_flex()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(small(whose.into(), ui::muted())),
                )
                .when_some(memory, |row, observation| {
                    row.child(
                        button("database-agent-note-memory")
                            .label(t("See it in Memory"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(AgentEvent::OpenMemory(MemoryTarget {
                                    project: Some(PROJECT.into()),
                                    observation,
                                }));
                            })),
                    )
                })
                .when_some(undo, |row, busy| {
                    row.child(
                        button("database-agent-note-undo")
                            .label(t("Undo"))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.undo_note(id, cx))),
                    )
                }),
        )
}
