//! Taking a database offline, with who that cuts off, and bringing it back.

use gentle_core::sql::scripts::{self, Secret, Session, Sessions, parse_sessions, sessions_query};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::{check, line};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

/// Other people's connections named one by one; the rest are counted.
const NAMED: usize = 5;

pub(super) struct SetState {
    database: String,
    offline: bool,
    close: bool,
    /// `None` until the server says.
    using: Option<Using>,
}

/// Who is in the database.
pub(super) struct Using {
    others: Vec<Session>,
    /// This login sees everyone's connections.
    complete: bool,
    /// The app's own, in words.
    own: Vec<String>,
}

impl SetState {
    pub(super) fn new(database: String, offline: bool) -> Self {
        Self {
            database,
            offline,
            close: false,
            using: None,
        }
    }
}

/// `sa · PC-01 · Reports`, without what the client didn't say.
fn name(session: &Session) -> String {
    let parts = [&session.login, &session.host, &session.program];
    let parts = parts.into_iter().map(|part| part.trim());
    let elsewhere = session.elsewhere.then(|| t("from another database"));
    let parts: Vec<_> = (parts.filter(|part| !part.is_empty()))
        .chain(elsewhere)
        .collect();
    parts.join(" · ")
}

impl Using {
    fn new(Sessions { found, complete }: Sessions, own: &[(i32, String)]) -> Self {
        let (ours, others): (Vec<_>, Vec<_>) =
            (found.into_iter()).partition(|session| own.iter().any(|(id, _)| *id == session.id));
        let is_in = |id: &i32| ours.iter().any(|session| session.id == *id);
        let own = own.iter().filter(|(id, _)| is_in(id));
        Self {
            others,
            complete,
            own: own.map(|(_, name)| name.clone()).collect(),
        }
    }

    fn render(&self) -> Div {
        let count = self.others.len();
        let text = match (count, self.complete) {
            (0, true) => {
                "Nobody else is connected to it, nor using it from another database, right now."
            }
            (0, false) => "No other connection is in sight.",
            (1, true) => "{count} other connection is using it:",
            (_, true) => "{count} other connections are using it:",
            (1, false) => "At least {count} other connection is using it:",
            (_, false) => "At least {count} other connections are using it:",
        };
        let tone = if count > 0 { ui::warning() } else { ui::fg() };
        let named = self.others.iter().take(NAMED).map(name);
        let more = count.checked_sub(NAMED).filter(|more| *more > 0);
        v_flex()
            .debug_selector(|| "database-form-using".into())
            .gap_1()
            .child(line(t(text).replace("{count}", &count.to_string()), tone))
            .children(named.map(|name| line(format!("• {name}"), ui::muted())))
            .children(more.map(|more| {
                let text = t("…and {count} more").replace("{count}", &more.to_string());
                line(text, ui::muted())
            }))
            .when(!self.complete, |list| {
                let text = "This login can't see everyone's connections, so there may be more.";
                list.child(line(t(text), ui::warning()))
            })
            .when(!self.own.is_empty(), |list| {
                let text = t("Of this window, also: {names}.");
                list.child(
                    line(text.replace("{names}", &self.own.join(", ")), ui::warning())
                        .debug_selector(|| "database-form-own".into()),
                )
            })
    }
}

/// Ask who is in `database`.
pub(super) fn ask_who<F: Page>(
    runner: &mut Runner<F>,
    database: &str,
    window: &mut Window,
    cx: &mut Context<Runner<F>>,
    keep: fn(&mut F, Using),
) {
    runner.ask(
        sessions_query(database),
        window,
        cx,
        move |this, set, _, cx| {
            let own = this.own_sessions(cx);
            keep(&mut this.form, Using::new(parse_sessions(&set), &own));
        },
    );
}

/// Who is in it, and whether to `close` their connections; `unclosed` is what
/// happens without that.
pub(super) fn who<F: Page>(
    using: Option<&Using>,
    close: bool,
    unclosed: &'static str,
    cx: &mut Context<Runner<F>>,
    set: fn(&mut F, bool),
) -> [Div; 2] {
    let using = match using {
        Some(using) => using.render(),
        None => line(t("Finding out who is using it…"), ui::muted()),
    };
    let (what, tone) = match close {
        true => (
            "All of them are cut off, this window's too and the ones that use it from another database, and what they haven't committed is undone.",
            ui::warning(),
        ),
        false => (unclosed, ui::muted()),
    };
    let check = check(
        "database-form-close-connections",
        t("Close its connections"),
        close,
        cx,
        set,
    );
    let check = div()
        .debug_selector(|| "database-form-close-box".into())
        .self_start()
        .child(check);
    [
        using,
        v_flex().gap_1().child(check).child(line(t(what), tone)),
    ]
}

impl Page for SetState {
    fn title(&self) -> String {
        t(match self.offline {
            true => "Take “{name}” offline",
            false => "Bring “{name}” online",
        })
        .replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        if !runner.form.offline {
            return;
        }
        let database = runner.form.database.clone();
        ask_who(runner, &database, window, cx, |form, using| {
            form.using = Some(using);
        });
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        scripts::SetState {
            database: self.database.clone(),
            offline: self.offline,
            close_connections: self.close,
        }
        .script()
        .map_err(explain)
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let fields = v_flex().gap_3();
        if !form.offline {
            let text = "It opens again to everyone who can use it.";
            return fields.child(line(t(text), ui::fg()));
        }
        fields
            .child(line(
                t("Nobody can use it until it is brought online again. Its files stay as they are."),
                ui::fg(),
            ))
            .children(who(
                form.using.as_ref(),
                form.close,
                "While someone is using it the script fails at once and changes nothing.",
                cx,
                |form, on| form.close = on,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Session, Sessions, Using, name};

    #[test]
    fn the_windows_own_connections_are_told_from_the_others() {
        let session = |id, login: &str| Session {
            id,
            login: login.into(),
            host: String::new(),
            program: "Reports".into(),
            elsewhere: id == 78,
        };
        let found = Sessions {
            found: vec![session(51, "sa"), session(77, "ana")],
            complete: false,
        };
        // The explorer's is in another database.
        let own = [(51, "Query 1".to_owned()), (52, "explorer".to_owned())];
        let using = Using::new(found, &own);
        assert_eq!(using.others, [session(77, "ana")]);
        assert_eq!(using.own, ["Query 1"]);
        assert_eq!(name(&using.others[0]), "ana · Reports");
        assert_eq!(
            name(&session(78, "eva")),
            "eva · Reports · from another database"
        );
    }
}
