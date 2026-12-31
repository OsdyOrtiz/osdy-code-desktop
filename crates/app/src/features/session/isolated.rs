//! A session for one screen of the app: it has that screen's tools and nothing
//! else. No shell, files, commands, extensions of the user or other sessions.
//! It starts only on this computer and only once its extension says which tools
//! it has; it never falls back to an ordinary one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use async_channel::Receiver;
use gentle_core::backend::Backend;
use gentle_core::i18n::fill;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, v_flex};
use gpui_kit::*;
use pi_rpc::{Incoming, LaunchSpec};

use super::SessionView;
use crate::shared::i18n::{language, t};
use crate::shared::ui;

/// What its extension writes in the mailbox once it runs.
pub const READY: &str = "ready.json";

#[derive(serde::Deserialize)]
struct Ready {
    /// The names of the ones it has.
    tools: Vec<String>,
    /// The files its tools and commands come from.
    sources: Vec<String>,
    /// Pi took `--offline`: it installs no packages.
    offline: bool,
}

/// How long it may take: a cold start is a few seconds.
const READY_WAIT: Duration = Duration::from_secs(45);
const READY_POLL: Duration = Duration::from_millis(50);
/// Lines of its errors shown when it ends before that.
const SAID: usize = 12;

#[derive(Clone)]
pub struct Isolated {
    pub tools: &'static [&'static str],
    pub extension: PathBuf,
    /// The variable that tells the extension where its mailbox is.
    pub mailbox_env: &'static str,
    /// Of this session only.
    pub mailbox: PathBuf,
    /// Where its conversations are kept, out of every other list of them.
    pub sessions: PathBuf,
    /// In English, as the examples: `t` puts them in the person's language.
    pub hint: &'static str,
    pub greeting: &'static str,
    pub examples: &'static [&'static str],
}

impl Isolated {
    /// Its launch in `cwd`. A backend elsewhere starts through `pi_rpc`'s
    /// ordinary launch, which gives every agent the app's extensions.
    pub(super) fn launch(&self, runs_on: &Backend, cwd: &Path) -> Result<LaunchSpec> {
        if !matches!(runs_on, Backend::Local) {
            bail!(fill(
                t(
                    "This assistant only works with Gentle Shell on this computer, and agents run on {backend}."
                ),
                &[("backend", &runs_on.label_in(language()))],
            ));
        }
        if !self.extension.is_file() || !self.mailbox.is_dir() {
            bail!(t("The assistant's own files couldn't be written."));
        }
        // Of the process before it.
        let ready = self.mailbox.join(READY);
        if ready.exists() {
            std::fs::remove_file(&ready)?;
        }
        let mut spec = LaunchSpec::isolated(cwd, self.tools, &self.extension, &self.sessions)?;
        spec.env.push((
            self.mailbox_env.into(),
            self.mailbox.clone().into_os_string(),
        ));
        Ok(spec)
    }

    /// Wait for its extension, and refuse a session with any other tool,
    /// without one of its own, with something of another extension, or that
    /// could install one. What it says meanwhile isn't kept.
    pub(super) async fn confirm(
        &self,
        incoming: &Receiver<Incoming>,
        executor: &BackgroundExecutor,
    ) -> Result<()> {
        let ready = self.mailbox.join(READY);
        let mut said = Vec::new();
        for _ in 0..READY_WAIT.as_millis() / READY_POLL.as_millis() {
            while let Ok(incoming) = incoming.try_recv() {
                match incoming {
                    Incoming::Stderr(line) => said.push(line),
                    Incoming::Exited(_) => {
                        let from = said.len().saturating_sub(SAID);
                        let why = t("The assistant's session ended before it was ready.");
                        bail!("{why}\n{}", said[from..].join("\n"));
                    }
                    Incoming::Event(_) | Incoming::Ui(_) => {}
                }
            }
            if let Ok(text) = std::fs::read_to_string(&ready) {
                return self.check(&text);
            }
            executor.timer(READY_POLL).await;
        }
        Err(anyhow!(t("The assistant's session didn't answer in time.")))
    }

    fn check(&self, ready: &str) -> Result<()> {
        let Ready {
            mut tools,
            sources,
            offline,
        } = serde_json::from_str(ready)?;
        tools.sort();
        let mut own = self.tools.to_vec();
        own.sort_unstable();
        if tools != own {
            bail!(fill(
                t(
                    "The assistant didn't start: its session doesn't have exactly its own tools ({tools})."
                ),
                &[("tools", &tools.join(", "))],
            ));
        }
        let own = std::fs::canonicalize(&self.extension)?;
        let others = sources
            .iter()
            .filter(|source| std::fs::canonicalize(source).map_or(true, |source| source != own));
        let others: Vec<_> = others.map(String::as_str).collect();
        // Its own tools have a source: without one, what is told isn't enough.
        if sources.is_empty() || !others.is_empty() {
            bail!(fill(
                t(
                    "The assistant didn't start: something else is loaded in its session ({sources})."
                ),
                &[("sources", &others.join(", "))],
            ));
        }
        if !offline {
            bail!(t(
                "The assistant didn't start: Pi could install packages in its session."
            ));
        }
        Ok(())
    }
}

/// Whether Pi would take `text` for a command or a template: `/` and a name,
/// which is anything up to a space. Not a SQL comment, `/*`: that name isn't
/// looked for in a session without extensions or templates.
fn is_command(text: &str) -> bool {
    let name = text.trim_start().strip_prefix('/');
    let first = name.and_then(|name| name.chars().next());
    first.is_some_and(|first| first != '*' && !first.is_whitespace())
}

impl SessionView {
    /// Give it only `isolated`'s tools; set before its backend starts.
    pub fn set_isolated(&mut self, isolated: Isolated) {
        self.composer_placeholder = isolated.hint;
        self.isolated = Some(isolated);
    }

    /// Why `text` can't be sent here; `None` in an ordinary tab.
    pub(super) fn refusal(&self, text: &str, shell: bool) -> Option<&'static str> {
        self.isolated.as_ref()?;
        (shell || is_command(text)).then(|| {
            t("This assistant has no commands and runs nothing: write to it in plain words.")
        })
    }

    /// It is up without a model: the usual one may come from an extension,
    /// which it doesn't load.
    pub fn lacks_model(&self) -> bool {
        self.models.loaded && self.models.current.is_none() && !self.models.available.is_empty()
    }

    /// What an empty conversation shows. An example goes to the composer, to
    /// be read before it is sent.
    pub(super) fn render_examples(&self, isolated: &Isolated, cx: &mut Context<Self>) -> Div {
        let examples = isolated.examples.iter().enumerate().map(|(at, example)| {
            let example = t(example);
            div()
                .id(("isolated-example", at))
                .debug_selector(move || format!("isolated-example-{at}"))
                .w_full()
                .px_3()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .bg(ui::surface())
                .hover(|row| row.bg(ui::surface_hover()))
                .text_size(rems(13. / 16.))
                .text_color(ui::fg())
                .child(example)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.composer.update(cx, |composer, cx| {
                        composer.set_value(example, window, cx);
                        composer.focus(window, cx);
                    });
                }))
        });
        v_flex()
            .w_full()
            .pt_6()
            .gap_2()
            .items_center()
            .child(Icon::new(IconName::Bot).text_color(ui::petal()))
            .child(
                div()
                    .pb_2()
                    .text_center()
                    .text_size(rems(13. / 16.))
                    .text_color(ui::muted())
                    .child(t(isolated.greeting)),
            )
            .children(examples)
    }
}

#[cfg(all(test, unix))]
mod tests;
