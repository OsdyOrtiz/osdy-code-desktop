//! What was decided of this database another time. It comes back by itself when
//! its columns are read, and is only what the page starts with: all that is
//! asked and marked is so again. `records` has the file, and
//! [`Saved`] what goes in it.

use std::path::PathBuf;

use gentle_core::genui::timeline::{date_of, day_of};
use gentle_core::sql::anonymize::run::Run;
use gentle_core::sql::anonymize::saved::{Fit, Saved};
use gentle_core::usage::{stats::today, time::date_in};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::choices::{Choices, Tab, leader};
use super::columns::Columns;
use super::parts::{button, heading, line, noted};
use super::work::Engine;
use super::{Anonymizer, records, words};
use crate::features::usage::{local_offset_secs, now_ms};
use crate::shared::i18n::{language, t};
use crate::shared::ui;

/// The file of this database.
pub(super) enum File {
    Missing,
    /// It is there and says nothing: it isn't used, nor in the way.
    Unread,
    There(Saved),
}

pub(super) struct Kept {
    pub(super) file: File,
    /// How it was to the columns of today, while it is what the page began with.
    pub(super) fit: Option<Fit>,
    /// How many fixed texts aren't in it, as none ever is.
    without: usize,
    /// Why the last thing done to the file didn't work.
    failed: Option<&'static str>,
}

impl Kept {
    pub(super) fn new(file: File) -> Self {
        Self {
            file,
            fit: None,
            without: 0,
            failed: None,
        }
    }

    /// What there is to say of it.
    fn said(&self) -> Option<(IconName, Hsla, String)> {
        let warned = |text| Some((IconName::TriangleAlert, ui::warning(), t(text).to_owned()));
        if let Some(failed) = self.failed {
            return warned(failed);
        }
        let saved = match &self.file {
            File::Missing => return None,
            File::Unread => {
                return warned(
                    "The saved configuration can't be read, so it isn't used. You can save another one over it.",
                );
            }
            File::There(saved) => saved,
        };
        let day = day_of(&saved.day).map_or(saved.day.clone(), |day| date_in(language(), day));
        let text = match &self.fit {
            Some(_) => "It begins with the configuration saved on {date}",
            None => "There is a configuration saved on {date}",
        };
        let mut parts = vec![t(text).replace("{date}", &day)];
        let mut more = |count, one, many| {
            if count > 0 {
                parts.push(words::count(count, one, many));
            }
        };
        if let Some(fit) = &self.fit {
            more(fit.new.len(), "{count} new column", "{count} new columns");
            more(
                fit.changed.len() + fit.tied.len(),
                "{count} that changed",
                "{count} that have changed",
            );
            more(fit.gone, "{count} that is gone", "{count} that are gone");
        }
        more(
            self.without,
            "without its fixed text, which has to be written again",
            "without its {count} fixed texts, which have to be written again",
        );
        Some((IconName::Save, ui::muted(), parts.join(" · ")))
    }

    pub(super) fn render(&self) -> Option<Div> {
        let (icon, tone, text) = self.said()?;
        Some(
            noted(icon, tone, text)
                .debug_selector(|| "database-anonymize-kept".into())
                .text_color(tone),
        )
    }
}

impl Columns {
    /// As it was saved, where it still can be.
    pub(super) fn use_saved(&mut self, run: &Run) {
        let File::There(saved) = &self.kept.file else {
            return;
        };
        let mut fit = saved.fit(run.tables(), &run.types(), run.findings());
        self.choices.take(run, &fit);
        // Nothing is asked of the others until they are brought in.
        for ids in [&mut fit.new, &mut fit.changed, &mut fit.tied] {
            ids.retain(|id| self.choices.asked.contains(&leader(run, *id)));
        }
        self.kept.without = self.choices.fixed_texts(run);
        (self.kept.fit, self.kept.failed) = (Some(fit), None);
        self.show(run, Tab::All);
    }

    /// The file isn't the one the page knew.
    fn keep(&mut self, run: &Run, kept: Kept) {
        self.kept = kept;
        if self.tab == Tab::New {
            self.show(run, Tab::All);
        }
    }

    fn use_proposals(&mut self, run: &Run) {
        self.choices = Choices::new(run);
        (self.kept.fit, self.kept.without, self.kept.failed) = (None, 0, None);
        self.show(run, Tab::All);
    }
}

impl Anonymizer {
    /// The app's folder, and the server and the database it is about.
    fn about(&self) -> Option<(PathBuf, (String, String))> {
        let run = self.engine.as_ref().and_then(Engine::run)?;
        let (server, database) = run.about()?;
        Some((self.data.clone()?, (server.into(), database.into())))
    }

    /// Read where it is used: it is as large as the names of the columns.
    pub(super) fn read_kept(&self) -> File {
        let Some((data, (server, database))) = self.about() else {
            return File::Missing;
        };
        match records::columns(&data, (&server, &database)) {
            Ok(Some(saved)) => File::There(saved),
            Ok(None) => File::Missing,
            Err(_) => File::Unread,
        }
    }

    /// Uses the one on the disk now: another window may have changed it.
    pub(super) fn use_kept(&mut self, cx: &mut Context<Self>) {
        let mut kept = Kept::new(self.read_kept());
        if matches!(kept.file, File::Missing) {
            kept.failed = Some("The saved configuration isn't there any more.");
        }
        self.with_columns(cx, |columns, run| {
            columns.keep(run, kept);
            columns.use_saved(run);
        });
    }

    /// What is decided now, over what there was.
    pub(super) fn save_columns(&mut self, cx: &mut Context<Self>) {
        let about = self.about();
        let run = self.engine.as_ref().and_then(Engine::run);
        let (Some(columns), Some(run)) = (&self.columns, run) else {
            return;
        };
        let mut saved = columns.choices.to_save(run);
        let without = columns.choices.fixed_texts(run);
        cx.spawn(async move |this, cx| {
            let written = cx.background_spawn(async move {
                let (data, (server, database)) = about?;
                saved.day = date_of(today(now_ms(), local_offset_secs()));
                records::save_columns(&data, (&server, &database), &saved).ok()?;
                Some(saved)
            });
            let written = written.await;
            let _ = this.update(cx, |this, cx| {
                this.keeps(cx, move |columns, run| {
                    let Some(saved) = written else {
                        columns.kept.failed =
                            Some("The configuration couldn't be saved on this computer.");
                        return;
                    };
                    let file = File::There(saved);
                    columns.keep(
                        run,
                        Kept {
                            without,
                            ..Kept::new(file)
                        },
                    );
                });
            });
        })
        .detach();
    }

    /// Takes the file out. What is decided in the page stays.
    pub(super) fn forget_columns(&mut self, cx: &mut Context<Self>) {
        let about = self.about();
        cx.spawn(async move |this, cx| {
            let gone = cx.background_spawn(async move {
                let (data, (server, database)) = about?;
                records::forget_columns(&data, (&server, &database)).ok()
            });
            let gone = gone.await.is_some();
            let _ = this.update(cx, |this, cx| {
                this.keeps(cx, move |columns, run| {
                    if !gone {
                        columns.kept.failed =
                            Some("The saved configuration couldn't be taken out of this computer.");
                        return;
                    }
                    columns.keep(run, Kept::new(File::Missing));
                });
            });
        })
        .detach();
    }

    /// `then`, without another look at what is decided: it didn't change.
    fn keeps(&mut self, cx: &mut Context<Self>, then: impl FnOnce(&mut Columns, &Run)) {
        let run = self.engine.as_ref().and_then(Engine::run);
        if let (Some(columns), Some(run)) = (&mut self.columns, run) {
            then(columns, run);
        }
        cx.notify();
    }

    fn save_label(kept: &Kept) -> &'static str {
        t(match kept.file {
            File::Missing => "Save this configuration",
            _ => "Save this one over it",
        })
    }

    /// Among the columns, all that can be done with it.
    pub(super) fn render_kept_menu(
        &self,
        columns: &Columns,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Does = fn(&mut Anonymizer, &mut Context<Anonymizer>);
        let missing = matches!(columns.kept.file, File::Missing);
        let all: [(&'static str, bool, Does); 4] = [
            (Self::save_label(&columns.kept), true, Self::save_columns),
            (t("Use the saved one"), !missing, Self::use_kept),
            (t("Use what the app proposes"), true, |this, cx| {
                this.with_columns(cx, Columns::use_proposals);
            }),
            (t("Forget the saved one"), !missing, Self::forget_columns),
        ];
        let page = cx.weak_entity();
        Button::new("database-anonymize-kept-menu")
            .debug_selector(|| "database-anonymize-kept-menu".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Save))
            .label(t("Saved configuration"))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                all.iter().fold(menu, |menu, (label, can, does)| {
                    let (page, does) = (page.clone(), *does);
                    let item = PopupMenuItem::new(*label).disabled(!can);
                    menu.item(item.on_click(move |_, _, cx| {
                        let _ = page.update(cx, does);
                    }))
                })
            })
    }

    /// In the review, where all of it is decided.
    pub(super) fn render_keep(&self, cx: &mut Context<Self>) -> Option<Div> {
        let kept = &self.columns.as_ref()?.kept;
        let save = button("database-anonymize-keep", "")
            .label(Self::save_label(kept))
            .outline()
            .xsmall()
            .on_click(cx.listener(|this, _, _, cx| this.save_columns(cx)));
        let about = t(
            "For the next time with this database: names, types and what is done with each column. No value is saved, nor a fixed text.",
        );
        Some(
            v_flex()
                .gap_1p5()
                .child(heading(t("Save what was decided")))
                .child(line(about, ui::muted()))
                .children(kept.render())
                .child(h_flex().child(save)),
        )
    }
}
