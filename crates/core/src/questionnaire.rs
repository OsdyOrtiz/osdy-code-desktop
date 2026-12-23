//! A several-question `ask_user_question` call, answered locally.
//!
//! Gentle Shell asks its questions one dialog at a time and can't go back, but
//! the tool call carries all of them. The app keeps the answers here while the
//! user moves between questions, and only once they submit does it reply to the
//! dialogs, one by one as they arrive.

use serde_json::Value;

/// The tool whose calls carry the questions.
pub const TOOL: &str = "ask_user_question";

/// The rows Gentle Shell adds to a question's options.
const CUSTOM_ROW: &str = "Type something.";
const DONE_ROW: &str = "Done";

/// Something the user can choose on a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Option(usize),
    /// Write an answer instead of (or, in a multi-select, besides) the options.
    Custom,
    /// Finish a multi-select, even with nothing picked.
    Done,
}

#[derive(Debug, Clone)]
pub struct Question {
    title: String,
    labels: Vec<String>,
    multi: bool,
    picked: Vec<bool>,
    custom: Option<String>,
    done: bool,
}

impl Question {
    fn parse(value: &Value) -> Option<Self> {
        let labels = value["options"]
            .as_array()?
            .iter()
            .map(|option| option["label"].as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            title: format!(
                "{}: {}",
                value["header"].as_str()?,
                value["question"].as_str()?
            ),
            picked: vec![false; labels.len()],
            labels,
            multi: value["multiSelect"].as_bool().unwrap_or(false),
            custom: None,
            done: false,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn label(&self, option: usize) -> &str {
        &self.labels[option]
    }

    pub fn multi(&self) -> bool {
        self.multi
    }

    /// The written answer, while the custom row is the one in use.
    pub fn custom(&self) -> Option<&str> {
        self.custom.as_deref()
    }

    pub fn is_picked(&self, row: Row) -> bool {
        match row {
            Row::Option(option) => self.picked[option],
            Row::Custom => self.custom.is_some(),
            Row::Done => false,
        }
    }

    /// The rows in the order they show. Gentle Shell closes a multi-select as
    /// soon as every option is on, so there is no room for a written answer.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = (0..self.labels.len()).map(Row::Option).collect();
        if !self.all_picked() {
            rows.push(Row::Custom);
        }
        if self.multi {
            rows.push(Row::Done);
        }
        rows
    }

    pub fn answered(&self) -> bool {
        match &self.custom {
            Some(text) => !text.trim().is_empty(),
            None => self.done || self.picked.contains(&true),
        }
    }

    fn all_picked(&self) -> bool {
        self.picked.iter().all(|picked| *picked)
    }

    fn choose(&mut self, row: Row) {
        match row {
            Row::Option(option) if self.multi => {
                self.picked[option] = !self.picked[option];
                if self.all_picked() {
                    self.custom = None;
                }
            }
            Row::Option(option) => {
                self.picked.fill(false);
                self.picked[option] = true;
                self.custom = None;
            }
            Row::Custom if self.multi && self.custom.is_some() => self.custom = None,
            Row::Custom => {
                if !self.multi {
                    self.picked.fill(false);
                }
                self.custom.get_or_insert_default();
            }
            Row::Done => self.done = true,
        }
    }

    /// The options that are on in a dialog, if the dialog asks this question.
    fn read_dialog(&self, title: &str, options: &[String]) -> Option<Vec<bool>> {
        let (labels, extra) = options.split_at_checked(self.labels.len())?;
        let expected: &[&str] = if self.multi {
            &[DONE_ROW, CUSTOM_ROW]
        } else {
            &[CUSTOM_ROW]
        };
        if title != self.title || extra != expected {
            return None;
        }
        labels
            .iter()
            .zip(&self.labels)
            .map(|(shown, label)| {
                let (on, shown) = if !self.multi {
                    (false, shown.as_str())
                } else if let Some(rest) = shown.strip_prefix("[x] ") {
                    (true, rest)
                } else {
                    (false, shown.strip_prefix("[ ] ")?)
                };
                (shown == label).then_some(on)
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct Questionnaire {
    questions: Vec<Question>,
    page: usize,
    /// The question Gentle Shell waits on. The ones before it were already
    /// answered (from a phone, say) and can't change.
    asked: Option<usize>,
    submitted: bool,
}

impl Questionnaire {
    /// The questions of a tool call. `None` with fewer than two: there is
    /// nowhere to go, so the plain dialog does.
    pub fn parse(args: &Value) -> Option<Self> {
        let questions = args["questions"]
            .as_array()?
            .iter()
            .map(Question::parse)
            .collect::<Option<Vec<_>>>()?;
        (questions.len() > 1).then_some(Self {
            questions,
            page: 0,
            asked: None,
            submitted: false,
        })
    }

    pub fn question(&self) -> &Question {
        &self.questions[self.page]
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn len(&self) -> usize {
        self.questions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.questions.is_empty()
    }

    pub fn can_go_back(&self) -> bool {
        self.page > self.asked.unwrap_or(0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.page + 1 < self.questions.len()
    }

    pub fn go_back(&mut self) {
        if self.can_go_back() {
            self.page -= 1;
        }
    }

    pub fn go_forward(&mut self) {
        if self.can_go_forward() {
            self.page += 1;
        }
    }

    /// Questions still without an answer.
    pub fn unanswered(&self) -> usize {
        self.questions[self.asked.unwrap_or(0)..]
            .iter()
            .filter(|question| !question.answered())
            .count()
    }

    /// Choose a row of the question on screen. A single answer, or the end of
    /// a multi-select, moves on to the next question.
    pub fn choose(&mut self, row: Row) {
        let question = &mut self.questions[self.page];
        question.choose(row);
        if row == Row::Done || (!question.multi && row != Row::Custom) {
            self.go_forward();
        }
    }

    pub fn write_custom(&mut self, text: &str) {
        if let Some(custom) = &mut self.questions[self.page].custom {
            *custom = text.to_string();
        }
    }

    pub fn submitted(&self) -> bool {
        self.submitted
    }

    /// Accept the answers, once every question has one.
    pub fn submit(&mut self) -> bool {
        self.submitted = self.unanswered() == 0;
        self.submitted
    }

    /// Take in the dialog Gentle Shell just opened. `false` when it isn't one
    /// of these questions.
    pub fn ask(&mut self, title: &str, options: &[String]) -> bool {
        let Some((index, on)) = self.find(title, options) else {
            return false;
        };
        if self.asked == Some(index) {
            // Asked again: an option was toggled from elsewhere.
            self.questions[index].picked = on;
        }
        self.asked = Some(index);
        self.page = self.page.max(index);
        true
    }

    /// The submitted answer to a dialog, one toggle at a time for a
    /// multi-select. `None` when the dialog isn't one of these questions.
    pub fn reply_select(&mut self, title: &str, options: &[String]) -> Option<String> {
        let (index, on) = self.find(title, options)?;
        self.asked = Some(index);
        let question = &self.questions[index];
        if question.multi
            && let Some(option) = (0..on.len()).find(|i| on[*i] != question.picked[*i])
        {
            return Some(options[option].clone());
        }
        Some(match &question.custom {
            Some(_) => CUSTOM_ROW.to_string(),
            None if question.multi => DONE_ROW.to_string(),
            None => question.labels[question.picked.iter().position(|picked| *picked)?].clone(),
        })
    }

    /// The submitted text for the input that follows the custom row.
    pub fn reply_input(&self, title: &str) -> Option<String> {
        let question = &self.questions[self.asked?];
        (question.title == title)
            .then(|| question.custom.clone())
            .flatten()
    }

    fn find(&self, title: &str, options: &[String]) -> Option<(usize, Vec<bool>)> {
        (self.asked.unwrap_or(0)..self.questions.len())
            .find_map(|i| Some((i, self.questions[i].read_dialog(title, options)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn form() -> Questionnaire {
        Questionnaire::parse(&json!({"questions": [
            {"header": "DB", "question": "Which?", "options": [{"label": "Pg"}, {"label": "My"}]},
            {"header": "OS", "question": "Where?", "multiSelect": true,
             "options": [{"label": "Mac"}, {"label": "Win"}, {"label": "Linux"}]},
            {"header": "Go", "question": "When?", "options": [{"label": "Now"}, {"label": "Later"}]},
        ]}))
        .unwrap()
    }

    /// What Gentle Shell does with the replies: the answer it ends up with per
    /// question, in its own dialog order.
    fn replay(form: &mut Questionnaire) -> Vec<String> {
        let mut answers = Vec::new();
        for question in form.questions.clone() {
            let mut on = vec![false; question.labels.len()];
            loop {
                let mut options: Vec<String> = question
                    .labels
                    .iter()
                    .zip(&on)
                    .map(|(label, on)| match (question.multi, on) {
                        (false, _) => label.clone(),
                        (true, true) => format!("[x] {label}"),
                        (true, false) => format!("[ ] {label}"),
                    })
                    .collect();
                if question.multi {
                    options.push("Done".into());
                }
                options.push("Type something.".into());
                let reply = form.reply_select(&question.title, &options).unwrap();
                let at = options.iter().position(|o| *o == reply).unwrap();
                let picked = || {
                    let picked = question.labels.iter().zip(&on).filter(|(_, on)| **on);
                    picked
                        .map(|(l, _)| l.as_str())
                        .collect::<Vec<_>>()
                        .join("+")
                };
                if reply == "Type something." {
                    let text = form.reply_input(&question.title).unwrap();
                    answers.push(format!("{}<{text}>", picked()));
                } else if question.multi && reply != "Done" {
                    on[at] = !on[at];
                    if !on.iter().all(|on| *on) {
                        continue;
                    }
                    answers.push("all".into());
                } else if question.multi {
                    answers.push(picked());
                } else {
                    answers.push(reply);
                }
                break;
            }
        }
        answers
    }

    #[test]
    fn a_single_question_keeps_the_plain_dialog() {
        let one = json!({"questions": [
            {"header": "DB", "question": "Which?", "options": [{"label": "Pg"}, {"label": "My"}]},
        ]});
        assert!(Questionnaire::parse(&one).is_none());
        assert!(Questionnaire::parse(&json!({})).is_none());
    }

    #[test]
    fn looking_ahead_answers_nothing_and_going_back_changes_an_answer() {
        let mut form = form();
        assert!(!form.can_go_back());
        form.go_forward();
        form.go_forward();
        form.go_forward();
        assert_eq!((form.page(), form.can_go_forward()), (2, false));
        assert_eq!(form.unanswered(), 3);
        assert!(!form.submit());

        form.go_back();
        form.go_back();
        form.choose(Row::Option(0));
        assert_eq!(form.page(), 1);
        form.choose(Row::Option(0));
        form.choose(Row::Option(2));
        assert_eq!(form.page(), 1);
        form.choose(Row::Done);
        form.choose(Row::Option(1));
        form.go_back();
        form.go_back();
        assert!(form.question().is_picked(Row::Option(0)));
        form.choose(Row::Option(1));

        assert!(form.submit());
        assert_eq!(replay(&mut form), ["My", "Mac+Linux", "Later"]);
    }

    #[test]
    fn written_answers_and_the_multi_select_edges_replay() {
        let mut form = form();
        form.choose(Row::Custom);
        assert_eq!((form.page(), form.unanswered()), (0, 3));
        form.write_custom("  ");
        assert_eq!(form.unanswered(), 3);
        form.write_custom("SQLite");
        form.go_forward();
        form.choose(Row::Option(1));
        form.choose(Row::Custom);
        form.write_custom("BSD");
        form.go_forward();
        form.choose(Row::Option(0));
        assert!(form.submit());
        assert_eq!(replay(&mut form.clone()), ["<SQLite>", "Win<BSD>", "Now"]);

        // Every option on leaves no written answer.
        form.go_back();
        form.choose(Row::Option(0));
        form.choose(Row::Option(2));
        assert!(!form.question().rows().contains(&Row::Custom));
        assert_eq!(replay(&mut form.clone())[1], "all");

        // Done with nothing on is an answer.
        for option in 0..3 {
            form.choose(Row::Option(option));
        }
        assert_eq!(form.unanswered(), 1);
        form.choose(Row::Done);
        assert!(form.submit());
        assert_eq!(replay(&mut form)[1], "");
    }

    #[test]
    fn questions_answered_elsewhere_are_closed() {
        let mut form = form();
        let first = ["Pg", "My", "Type something."].map(String::from);
        assert!(form.ask("DB: Which?", &first));
        assert!(!form.ask("Other", &first));
        let second =
            |mac: &str| [mac, "[ ] Win", "[ ] Linux", "Done", "Type something."].map(String::from);
        assert!(form.ask("OS: Where?", &second("[ ] Mac")));
        assert_eq!((form.page(), form.can_go_back()), (1, false));
        assert_eq!(form.unanswered(), 2);
        assert!(form.ask("OS: Where?", &second("[x] Mac")));
        assert!(form.question().is_picked(Row::Option(0)));
        assert!(!form.ask("DB: Which?", &first));
    }
}
