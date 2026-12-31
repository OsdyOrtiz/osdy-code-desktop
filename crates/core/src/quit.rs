//! Quitting while work is running: what would stop, and how the question
//! before quitting says it. Quitting stops every agent tab's backend with
//! its subagents and background jobs (SIGTERM, then its process group; on
//! Windows its process tree and the job object) and closes every
//! terminal's shell with what runs in it.

use crate::i18n::{Language, tr};

/// What quitting now would interrupt or lose, across every workspace.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Running {
    /// Agents in the middle of a turn (a `!command` included).
    pub agents_working: usize,
    /// Agents waiting for an answer to one of their questions.
    pub agents_waiting: usize,
    /// Subagents still running.
    pub subagents: usize,
    /// Background jobs still running.
    pub jobs: usize,
    /// Terminals with a command running at their prompt.
    pub terminals: usize,
    /// Scripts running in the Database screen.
    pub queries: usize,
    /// Its queries whose session has a transaction open.
    pub transactions: usize,
    /// Files and scripts with edits not saved.
    pub unsaved: usize,
    /// Results of the Database screen with changes to their rows not written.
    pub changes: usize,
    /// Its tables with changes to their design not made.
    pub designs: usize,
}

impl Running {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The question's text; none when quitting interrupts nothing.
    pub fn warning(&self, language: Language) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let stops = self.stops(language);
        let mut sentences = Vec::new();
        if !stops.is_empty() {
            sentences.push(
                tr(language, "Quitting stops {items}.").replace("{items}", &join(language, &stops)),
            );
        }
        if self.queries > 0 {
            sentences.push(
                tr(
                    language,
                    "What a database script did outside a transaction stays, and a restore stopped halfway leaves its database unusable until it is restored again.",
                )
                .to_string(),
            );
        }
        if self.transactions > 0 {
            let template = if self.transactions == 1 {
                "{count} open transaction in a database is undone."
            } else {
                "{count} open transactions in databases are undone."
            };
            sentences
                .push(tr(language, template).replace("{count}", &self.transactions.to_string()));
        }
        if self.unsaved > 0 {
            let template = if self.unsaved == 1 {
                "Unsaved edits in {count} file are lost."
            } else {
                "Unsaved edits in {count} files are lost."
            };
            sentences.push(tr(language, template).replace("{count}", &self.unsaved.to_string()));
        }
        if self.changes > 0 {
            let template = if self.changes == 1 {
                "Changes to rows not written in {count} result are lost."
            } else {
                "Changes to rows not written in {count} results are lost."
            };
            sentences.push(tr(language, template).replace("{count}", &self.changes.to_string()));
        }
        if self.designs > 0 {
            let template = if self.designs == 1 {
                "Changes to the design of {count} table that aren't made are lost."
            } else {
                "Changes to the design of {count} tables that aren't made are lost."
            };
            sentences.push(tr(language, template).replace("{count}", &self.designs.to_string()));
        }
        if self.agents_working + self.agents_waiting + self.subagents + self.jobs > 0 {
            sentences.push(tr(language, "Conversations stay on disk.").to_string());
        }
        Some(sentences.join(" "))
    }
    /// The question before an agent tab switches to another session (or
    /// starts a new one); none when nothing runs in the tab. Whether the
    /// switch stops the work is Gentle Shell's call, hence "may".
    pub fn switch_warning(&self, language: Language) -> Option<String> {
        let stops = self.stops(language);
        (!stops.is_empty()).then(|| {
            tr(language, "Switching sessions may stop {items}.")
                .replace("{items}", &join(language, &stops))
        })
    }

    /// What would stop, one counted phrase each.
    fn stops(&self, language: Language) -> Vec<String> {
        [
            (
                self.agents_working,
                "{count} agent at work",
                "{count} agents at work",
            ),
            (
                self.agents_waiting,
                "{count} agent waiting for your answer",
                "{count} agents waiting for your answer",
            ),
            (self.subagents, "{count} subagent", "{count} subagents"),
            (
                self.jobs,
                "{count} background job",
                "{count} background jobs",
            ),
            (
                self.terminals,
                "{count} command running in a terminal",
                "{count} commands running in terminals",
            ),
            (
                self.queries,
                "{count} script running in a database",
                "{count} scripts running in databases",
            ),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| {
            tr(language, if n == 1 { one } else { many }).replace("{count}", &n.to_string())
        })
        .collect()
    }
}

/// "a", "a and b", "a, b and c".
fn join(language: Language, items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}{}{last}", rest.join(", "), tr(language, " and ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_running_asks_nothing() {
        for language in Language::ALL {
            assert_eq!(Running::default().warning(language), None);
        }
    }

    #[test]
    fn the_warning_names_everything_that_stops() {
        let running = Running {
            agents_working: 2,
            agents_waiting: 1,
            subagents: 3,
            jobs: 1,
            terminals: 1,
            queries: 0,
            transactions: 0,
            unsaved: 0,
            changes: 0,
            designs: 0,
        };
        assert_eq!(
            running.warning(Language::English).as_deref(),
            Some(
                "Quitting stops 2 agents at work, 1 agent waiting for your answer, 3 subagents, \
                 1 background job and 1 command running in a terminal. Conversations stay on disk."
            )
        );
    }

    #[test]
    fn spanish_warning_localizes_counts_and_preserves_what_would_stop() {
        let singular = Running {
            agents_working: 1,
            agents_waiting: 1,
            subagents: 1,
            jobs: 1,
            terminals: 1,
            queries: 0,
            transactions: 0,
            unsaved: 1,
            changes: 0,
            designs: 0,
        };
        assert_eq!(
            singular.warning(Language::Spanish).as_deref(),
            Some(
                "Salir detiene 1 agente en marcha, 1 agente que espera tu respuesta, 1 subagente, \
                 1 tarea en segundo plano y 1 comando en ejecución en un terminal. \
                 Se perderán los cambios sin guardar en 1 archivo. Las conversaciones se conservan en el disco."
            )
        );
        let plural = Running {
            agents_working: 2,
            agents_waiting: 2,
            subagents: 2,
            jobs: 2,
            terminals: 2,
            queries: 0,
            transactions: 0,
            unsaved: 2,
            changes: 0,
            designs: 0,
        };
        assert_eq!(
            plural.warning(Language::Spanish).as_deref(),
            Some(
                "Salir detiene 2 agentes en marcha, 2 agentes que esperan tu respuesta, 2 subagentes, \
                 2 tareas en segundo plano y 2 comandos en ejecución en terminales. \
                 Se perderán los cambios sin guardar en 2 archivos. Las conversaciones se conservan en el disco."
            )
        );
    }

    #[test]
    fn scripts_running_in_a_database_stop_too() {
        let warning = |queries, language| {
            let running = Running {
                queries,
                ..Running::default()
            };
            running.warning(language).unwrap()
        };
        let stays = "What a database script did outside a transaction stays, and a restore \
            stopped halfway leaves its database unusable until it is restored again.";
        let queda = "Lo que un script de base de datos hizo fuera de una transacción se \
            conserva, y una restauración interrumpida a medias deja su base de datos \
            inutilizable hasta que se vuelva a restaurar.";
        assert_eq!(
            warning(1, Language::English),
            format!("Quitting stops 1 script running in a database. {stays}")
        );
        assert_eq!(
            warning(2, Language::English),
            format!("Quitting stops 2 scripts running in databases. {stays}")
        );
        assert_eq!(
            warning(1, Language::Spanish),
            format!("Salir detiene 1 script en ejecución en una base de datos. {queda}")
        );
        assert_eq!(
            warning(2, Language::Spanish),
            format!("Salir detiene 2 scripts en ejecución en bases de datos. {queda}")
        );
    }

    #[test]
    fn an_open_transaction_is_undone_and_stops_nothing() {
        let running = |transactions| Running {
            transactions,
            ..Running::default()
        };
        for (count, language, text) in [
            (
                1,
                Language::English,
                "1 open transaction in a database is undone.",
            ),
            (
                2,
                Language::English,
                "2 open transactions in databases are undone.",
            ),
            (
                1,
                Language::Spanish,
                "Se deshace 1 transacción abierta en una base de datos.",
            ),
            (
                2,
                Language::Spanish,
                "Se deshacen 2 transacciones abiertas en bases de datos.",
            ),
        ] {
            assert_eq!(running(count).warning(language).as_deref(), Some(text));
        }
    }

    #[test]
    fn changes_to_rows_are_lost_and_stop_nothing() {
        let running = |changes| Running {
            changes,
            ..Running::default()
        };
        for (count, language, text) in [
            (
                1,
                Language::English,
                "Changes to rows not written in {count} result are lost.",
            ),
            (
                2,
                Language::English,
                "Changes to rows not written in {count} results are lost.",
            ),
            (
                1,
                Language::Spanish,
                "Se pierden los cambios en filas sin escribir de {count} resultado.",
            ),
            (
                2,
                Language::Spanish,
                "Se pierden los cambios en filas sin escribir de {count} resultados.",
            ),
        ] {
            let text = text.replace("{count}", &count.to_string());
            assert_eq!(running(count).warning(language), Some(text));
        }
    }

    #[test]
    fn changes_to_a_design_are_lost_and_stop_nothing() {
        let running = |designs| Running {
            designs,
            ..Running::default()
        };
        for (count, language, text) in [
            (
                1,
                Language::English,
                "Changes to the design of 1 table that aren't made are lost.",
            ),
            (
                2,
                Language::Spanish,
                "Se pierden los cambios sin hacer en el diseño de 2 tablas.",
            ),
        ] {
            assert_eq!(running(count).warning(language).as_deref(), Some(text));
        }
    }

    #[test]
    fn switching_sessions_warns_only_when_the_tab_runs_something() {
        for language in Language::ALL {
            assert_eq!(Running::default().switch_warning(language), None);
        }
        let running = Running {
            agents_working: 1,
            jobs: 2,
            subagents: 1,
            ..Running::default()
        };
        assert_eq!(
            running.switch_warning(Language::English).as_deref(),
            Some("Switching sessions may stop 1 agent at work, 1 subagent and 2 background jobs.")
        );
        assert_eq!(
            running.switch_warning(Language::Spanish).as_deref(),
            Some(
                "Cambiar de sesión puede detener 1 agente en marcha, 1 subagente y 2 tareas en segundo plano."
            )
        );
        let waiting = Running {
            agents_waiting: 1,
            ..Running::default()
        };
        assert_eq!(
            waiting.switch_warning(Language::English).as_deref(),
            Some("Switching sessions may stop 1 agent waiting for your answer.")
        );
    }

    #[test]
    fn terminals_and_unsaved_files_alone_say_nothing_of_conversations() {
        let running = Running {
            terminals: 2,
            unsaved: 1,
            ..Running::default()
        };
        assert_eq!(
            running.warning(Language::English).as_deref(),
            Some(
                "Quitting stops 2 commands running in terminals. Unsaved edits in 1 file are lost."
            )
        );
        let unsaved = Running {
            unsaved: 3,
            ..Running::default()
        };
        assert_eq!(
            unsaved.warning(Language::English).as_deref(),
            Some("Unsaved edits in 3 files are lost.")
        );
        assert_eq!(
            running.warning(Language::Spanish).as_deref(),
            Some(
                "Salir detiene 2 comandos en ejecución en terminales. Se perderán los cambios sin guardar en 1 archivo."
            )
        );
        assert_eq!(
            unsaved.warning(Language::Spanish).as_deref(),
            Some("Se perderán los cambios sin guardar en 3 archivos.")
        );
    }
}
