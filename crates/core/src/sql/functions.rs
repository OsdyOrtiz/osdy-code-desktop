//! The functions a script can call, the server's and a database's own: how they
//! are found, what is told of each and what choosing one writes.
//!
//! [`list`] is the only list of the server's: what the editor completes and
//! colors comes from it too. Their texts are in English, and [`cards`] tells
//! them in the language of the interface.

use std::ops::Range;
use std::rc::Rc;
use std::sync::LazyLock;

use super::complete::written;
use super::schema;
use crate::i18n::{Language, tr};

mod list;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Text,
    Dates,
    Numbers,
    Totals,
    Window,
    Conversion,
    Nulls,
    Json,
    System,
    /// The database's.
    Own,
}

impl Group {
    pub const ALL: [Self; 10] = [
        Self::Text,
        Self::Dates,
        Self::Numbers,
        Self::Totals,
        Self::Window,
        Self::Conversion,
        Self::Nulls,
        Self::Json,
        Self::System,
        Self::Own,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Dates => "Date and time",
            Self::Numbers => "Numbers",
            Self::Totals => "Totals",
            Self::Window => "Over a window",
            Self::Conversion => "Conversion",
            Self::Nulls => "Nulls and conditions",
            Self::Json => "JSON",
            Self::System => "About the system",
            Self::Own => "In this database",
        }
    }
}

/// One a parameter takes, as `month` for a part of a date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    pub word: &'static str,
    pub help: &'static str,
    /// Its short form, or nothing.
    pub short: &'static str,
}

impl Word {
    const fn new(word: &'static str, help: &'static str, short: &'static str) -> Self {
        Self { word, help, short }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Always,
    Optional,
    /// In place of the first one: `COUNT(column)` for `COUNT(*)`.
    Instead,
}

struct Parameter {
    /// It goes in the script until it is replaced, unless `writes` does.
    name: &'static str,
    writes: Option<&'static str>,
    kind: &'static str,
    help: &'static str,
    need: Need,
    words: &'static [Word],
}

const fn takes(name: &'static str, kind: &'static str, help: &'static str) -> Parameter {
    Parameter {
        name,
        writes: None,
        kind,
        help,
        need: Need::Always,
        words: &[],
    }
}

impl Parameter {
    const fn optional(mut self) -> Self {
        self.need = Need::Optional;
        self
    }

    const fn instead(mut self) -> Self {
        self.need = Need::Instead;
        self
    }

    const fn writes(mut self, text: &'static str) -> Self {
        self.writes = Some(text);
        self
    }

    const fn from(mut self, words: &'static [Word]) -> Self {
        self.words = words;
        self
    }
}

/// One of the server's.
struct Function {
    name: &'static str,
    group: Group,
    /// What it does.
    what: &'static str,
    /// Others to find it by.
    words: &'static str,
    parameters: &'static [Parameter],
    returns: &'static str,
    /// When it isn't its parameters between commas: each goes as `{0}`, and
    /// what can be left out between brackets.
    signature: Option<&'static str>,
    example: &'static str,
    result: &'static str,
    note: &'static str,
    /// The version of SQL Server that brought it, when it isn't in all.
    since: &'static str,
    /// It gives a table, to read `FROM`.
    table: bool,
    /// The editor offers it after the language's words.
    rare: bool,
}

const fn function(name: &'static str, group: Group, what: &'static str) -> Function {
    Function {
        name,
        group,
        what,
        words: "",
        parameters: &[],
        returns: "",
        signature: None,
        example: "",
        result: "",
        note: "",
        since: "",
        table: false,
        rare: false,
    }
}

impl Function {
    const fn words(mut self, words: &'static str) -> Self {
        self.words = words;
        self
    }

    const fn parameters(mut self, parameters: &'static [Parameter]) -> Self {
        self.parameters = parameters;
        self
    }

    const fn returns(mut self, kind: &'static str) -> Self {
        self.returns = kind;
        self
    }

    const fn signature(mut self, signature: &'static str) -> Self {
        self.signature = Some(signature);
        self
    }

    const fn example(mut self, script: &'static str, result: &'static str) -> Self {
        self.example = script;
        self.result = result;
        self
    }

    const fn note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }

    const fn since(mut self, version: &'static str) -> Self {
        self.since = version;
        self
    }

    const fn table(mut self) -> Self {
        self.table = true;
        self
    }

    const fn rare(mut self) -> Self {
        self.rare = true;
        self
    }

    /// `NAME({0}, {1} [, {2} [, {3}]])`.
    fn whole_signature(&self) -> String {
        if let Some(signature) = self.signature {
            return signature.to_owned();
        }
        let mut text = format!("{}(", self.name);
        let mut open = 0;
        for (at, parameter) in self.parameters.iter().enumerate() {
            let comma = if at == 0 { "" } else { ", " };
            if parameter.need == Need::Always {
                text.push_str(comma);
            } else {
                let space = if at == 0 { "" } else { " " };
                text.push_str(&format!("{space}[{comma}"));
                open += 1;
            }
            text.push_str(&format!("{{{at}}}"));
        }
        text.push_str(&"]".repeat(open));
        text.push(')');
        text
    }
}

/// One of the server's, for what the editor offers and colors.
pub(in crate::sql) struct Known {
    pub(in crate::sql) name: &'static str,
    /// What goes between its parentheses.
    pub(in crate::sql) arguments: String,
    pub(in crate::sql) rare: bool,
}

/// By name.
pub(in crate::sql) static KNOWN: LazyLock<Vec<Known>> = LazyLock::new(|| {
    let mut known: Vec<_> = (list::FUNCTIONS.iter())
        .map(|function| {
            let signature = function.whole_signature();
            let names: Vec<_> = function.parameters.iter().map(|p| p.name).collect();
            let text: String = (pieces(&signature))
                .map(|piece| match piece {
                    Piece::Text(text) => text,
                    Piece::Parameter(at) => names[at],
                })
                .collect();
            let open = text.find('(');
            let arguments = open.and_then(|open| text[open + 1..].split_once(')'));
            Known {
                name: function.name,
                arguments: arguments
                    .map(|(inside, _)| inside.to_owned())
                    .unwrap_or_default(),
                rare: function.rare,
            }
        })
        .collect();
    known.sort_by_key(|known| known.name);
    known
});

enum Piece<'a> {
    Text(&'a str),
    /// Its place among the parameters.
    Parameter(usize),
}

/// A signature cut where its parameters go.
fn pieces(signature: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut rest = signature;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let parameter = |text: &str| -> Option<(usize, usize)> {
            let inside = text.strip_prefix('{')?;
            let close = inside.find('}')?;
            Some((inside[..close].parse().ok()?, close + 2))
        };
        if let Some((at, length)) = parameter(rest) {
            rest = &rest[length..];
            return Some(Piece::Parameter(at));
        }
        let mut ends = rest.match_indices('{').map(|(at, _)| at);
        let end = ends.find(|&at| parameter(&rest[at..]).is_some());
        let (text, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        Some(Piece::Text(text))
    })
}

/// A signature without what can be left out.
fn required(signature: &str) -> String {
    let mut text = String::new();
    let mut depth = 0;
    for c in signature.chars() {
        match c {
            '[' => {
                depth += 1;
                text.truncate(text.trim_end().len());
            }
            ']' => depth -= 1,
            _ if depth > 0 => {}
            ' ' if text.ends_with('(') => {}
            ')' => {
                text.truncate(text.trim_end().len());
                text.push(c);
            }
            _ => text.push(c),
        }
    }
    // Of `* | column`, the first.
    while let Some(at) = text.find(" |") {
        let close = text[at..].find(')').map_or(text.len(), |close| at + close);
        text.replace_range(at..close, "");
    }
    text
}

/// A parameter, as its card tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// With its `@` when the function is a database's.
    pub name: String,
    /// What goes in the script in its place.
    pub writes: String,
    pub kind: String,
    /// Empty when nobody wrote it.
    pub help: &'static str,
    pub need: Need,
    pub words: Vec<Word>,
}

impl Taken {
    /// The words that go on from `typed`, all while nothing was.
    pub fn choices(&self, typed: &str) -> Vec<Word> {
        if typed == self.writes || typed.is_empty() {
            return self.words.clone();
        }
        let plain = |text: &str| fold(text).trim_start_matches('\'').to_owned();
        let start = plain(typed);
        if self.words.iter().any(|word| word.word == typed) {
            return Vec::new();
        }
        let fits = |word: &&Word| {
            plain(word.word).starts_with(&start)
                || fold(word.help)
                    .split(' ')
                    .any(|help| help.starts_with(&start))
                || word.short == start
        };
        self.words.iter().filter(fits).copied().collect()
    }
}

/// What a piece of a signature is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Name,
    Text,
    /// The brackets around what can be left out.
    Bracket,
    Parameter,
}

/// A function, told in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// As it is written: `dbo.[Cuota mensual]`.
    pub name: String,
    pub group: Group,
    /// What it does, when somebody wrote it.
    pub what: String,
    pub parameters: Vec<Taken>,
    pub returns: String,
    /// A script and what it gives. A database's own has none.
    pub example: Option<(&'static str, &'static str)>,
    pub note: &'static str,
    pub since: &'static str,
    /// It gives a table, to read `FROM`.
    pub table: bool,
    signature: String,
    keys: Keys,
}

/// What a search looks at, without accents or capitals.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Keys {
    /// With its schema and without it.
    names: Vec<String>,
    group: Vec<String>,
    /// In each language.
    words: [Vec<String>; 2],
    what: Vec<String>,
}

/// The server's by group, and then `own`, a database's.
pub fn cards(own: &[schema::Function], language: Language) -> Vec<Rc<Card>> {
    let server = list::FUNCTIONS
        .iter()
        .map(|function| known(function, language));
    let own = own.iter().map(|function| owned(function, language));
    server.chain(own).map(Rc::new).collect()
}

fn known(function: &'static Function, language: Language) -> Card {
    let told = |text: &'static str| tr(language, text);
    // A type's name is the same in any language; what describes one has spaces.
    let kind = |text: &'static str| match text.contains(' ') {
        true => told(text).to_owned(),
        false => text.to_owned(),
    };
    let both = |text: &str| Language::ALL.map(|language| words(tr(language, text)));
    let parameters = function.parameters.iter().map(|parameter| {
        // `año` in a card is `anio` in a script.
        let name = unaccented(told(parameter.name));
        Taken {
            writes: parameter
                .writes
                .map_or_else(|| name.clone(), |text| told(text).to_owned()),
            name,
            kind: kind(parameter.kind),
            help: told(parameter.help),
            need: parameter.need,
            words: (parameter.words.iter())
                .map(|word| Word {
                    help: told(word.help),
                    ..*word
                })
                .collect(),
        }
    });
    let mut what = both(function.what).concat();
    what.extend(both(function.group.title()).concat());
    Card {
        name: function.name.to_owned(),
        group: function.group,
        what: told(function.what).to_owned(),
        parameters: parameters.collect(),
        returns: kind(function.returns),
        example: Some((function.example, function.result)),
        note: told(function.note),
        since: function.since,
        table: function.table,
        signature: function.whole_signature(),
        keys: Keys {
            names: vec![fold(function.name)],
            group: both(function.group.title()).concat(),
            words: both(function.words),
            what,
        },
    }
}

fn owned(function: &schema::Function, language: Language) -> Card {
    let name = format!("{}.{}", written(&function.schema), written(&function.name));
    let columns = || {
        let columns = function.returns.iter();
        let columns = columns.map(|(name, kind)| format!("{} {kind}", written(name)));
        columns.collect::<Vec<_>>().join(", ")
    };
    let returns = match (function.table, &function.returns[..]) {
        (false, returns) => returns.iter().map(|(_, kind)| kind.clone()).collect(),
        (true, []) => tr(language, "a table").to_owned(),
        (true, _) => tr(language, "a table: {columns}").replace("{columns}", &columns()),
    };
    let holes: Vec<_> = (0..function.parameters.len())
        .map(|at| format!("{{{at}}}"))
        .collect();
    let title = Language::ALL
        .map(|language| words(tr(language, Group::Own.title())))
        .concat();
    let mut what = words(&function.description);
    what.extend(title.iter().cloned());
    Card {
        // A brace in a name isn't a parameter's place.
        signature: format!("{OWN}({})", holes.join(", ")),
        name,
        group: Group::Own,
        what: function.description.clone(),
        parameters: (function.parameters.iter())
            .map(|(name, kind)| Taken {
                name: name.clone(),
                writes: name.trim_start_matches('@').to_owned(),
                kind: kind.clone(),
                help: "",
                need: Need::Always,
                words: Vec::new(),
            })
            .collect(),
        returns,
        example: None,
        note: "",
        since: "",
        table: function.table,
        keys: Keys {
            names: vec![
                fold(&format!("{}.{}", function.schema, function.name)),
                fold(&function.name),
            ],
            group: title,
            words: Default::default(),
            what,
        },
    }
}

/// Stands for an own function's name in its signature.
const OWN: char = '\u{1}';

/// What choosing a function writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    /// Where each parameter is in it, and its place among the card's.
    pub gaps: Vec<Gap>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub range: Range<usize>,
    pub parameter: usize,
}

impl Card {
    /// How it is called, whole, and what each piece of it is.
    pub fn signature(&self) -> (String, Vec<(Range<usize>, Ink)>) {
        let (mut text, mut inks) = (String::new(), Vec::new());
        let mut push = |piece: &str, ink| {
            let start = text.len();
            text.push_str(piece);
            inks.push((start..text.len(), ink));
        };
        let own = self.group == Group::Own;
        let name = if own { 1 } else { self.name.len() };
        push(&self.name, Ink::Name);
        for piece in pieces(&self.signature[name..]) {
            match piece {
                Piece::Parameter(at) => {
                    let Taken { name, kind, .. } = &self.parameters[at];
                    match own {
                        true => push(&format!("{name} {kind}"), Ink::Parameter),
                        false => push(name, Ink::Parameter),
                    }
                }
                Piece::Text(piece) => {
                    for part in piece.split_inclusive(['[', ']']) {
                        let bracket = part.len() - part.trim_end_matches(['[', ']']).len();
                        let (plain, bracket) = part.split_at(part.len() - bracket);
                        for (part, ink) in [(plain, Ink::Text), (bracket, Ink::Bracket)] {
                            if !part.is_empty() {
                                push(part, ink);
                            }
                        }
                    }
                }
            }
        }
        (text, inks)
    }

    /// The call, with what it can't go without, between the characters
    /// `before` and `after` the place it goes in.
    pub fn write(&self, before: Option<char>, after: Option<char>) -> Written {
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let mut text = String::new();
        if word(before) {
            text.push(' ');
        }
        let mut gaps = Vec::new();
        for piece in pieces(&required(&self.signature)) {
            match piece {
                Piece::Text(piece) => match piece.strip_prefix(OWN) {
                    Some(rest) => text.extend([&self.name, rest]),
                    None => text.push_str(piece),
                },
                Piece::Parameter(parameter) => {
                    let start = text.len();
                    text.push_str(&self.parameters[parameter].writes);
                    gaps.push(Gap {
                        range: start..text.len(),
                        parameter,
                    });
                }
            }
        }
        if word(after) {
            text.push(' ');
        }
        Written { text, gaps }
    }

    /// The part of its name that `typed` is.
    pub fn matched(&self, typed: &str) -> Option<Range<usize>> {
        let typed = fold(typed);
        let typed = typed.trim();
        let mut folded = String::new();
        // Where each byte of it comes from.
        let mut places = Vec::new();
        for (at, c) in self.name.char_indices() {
            folded.push_str(&fold(c.encode_utf8(&mut [0; 4])));
            places.resize(folded.len(), at..at + c.len_utf8());
        }
        let at = folded.find(typed).filter(|_| !typed.is_empty())?;
        Some(places[at].start..places[at + typed.len() - 1].end)
    }

    /// How far `token` is from it, 0 for its very name.
    fn distance(&self, token: &str) -> Option<usize> {
        // Also `textos` for `texto`.
        let near = |word: &String| {
            word.starts_with(token)
                || word.chars().count() > 3
                    && (token.strip_prefix(&**word)).is_some_and(|end| end.chars().count() <= 2)
        };
        let named = self.keys.names.iter().filter_map(|name| {
            if name == token {
                Some(0)
            } else if name.starts_with(token) {
                Some(1000)
            } else {
                (token.chars().count() > 1 && name.contains(token)).then_some(2000)
            }
        });
        if let Some(named) = named.min() {
            return Some(named);
        }
        if self.keys.group.iter().any(near) {
            return Some(3000);
        }
        // The first words are the ones that fit it best.
        let words = self
            .keys
            .words
            .iter()
            .filter_map(|words| words.iter().position(near));
        if let Some(at) = words.min() {
            return Some(3000 + at);
        }
        self.keys.what.iter().any(near).then_some(5000)
    }
}

/// The places among `cards` of the ones that `typed` may mean, best first: by
/// their name, or by words of either language. All, by name, when it says
/// nothing.
pub fn search(cards: &[Rc<Card>], typed: &str) -> Vec<usize> {
    let typed = fold(typed);
    let tokens: Vec<_> = (typed.split(|c: char| c.is_whitespace() || c == ','))
        .filter(|token| !token.is_empty() && !says_nothing(token))
        .collect();
    let mut all: Vec<_> = (0..cards.len()).collect();
    if tokens.is_empty() {
        all.sort_by_key(|&at| cards[at].keys.names[0].trim_start_matches('@'));
        return all;
    }
    let mut found: Vec<_> = (all.into_iter())
        .filter_map(|at| {
            let far = tokens.iter().map(|token| cards[at].distance(token));
            Some((far.sum::<Option<usize>>()?, at))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, at)| at).collect()
}

/// The words of `text`, folded, that tell something.
fn words(text: &str) -> Vec<String> {
    let text = fold(text);
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty() && !says_nothing(word));
    words.map(str::to_owned).collect()
}

fn says_nothing(word: &str) -> bool {
    const ES: &[&str] = &[
        "a", "al", "con", "de", "del", "el", "en", "la", "las", "los", "para", "por", "un", "una",
        "y",
    ];
    const EN: &[&str] = &[
        "an", "and", "by", "for", "from", "in", "of", "the", "to", "with",
    ];
    ES.contains(&word) || EN.contains(&word)
}

/// Without accents, in the case it has.
fn unaccented(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' => Some('a'),
        'é' | 'è' | 'ë' | 'ê' => Some('e'),
        'í' | 'ì' | 'ï' | 'î' => Some('i'),
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => Some('o'),
        'ú' | 'ù' | 'ü' | 'û' => Some('u'),
        'ñ' => Some('n'),
        'ç' => Some('c'),
        // An accent apart from its letter.
        '\u{300}'..='\u{36f}' => None,
        _ => Some(c),
    };
    text.chars().filter_map(plain).collect()
}

/// As a search reads it: without accents or capitals.
fn fold(text: &str) -> String {
    unaccented(&text.to_lowercase())
}

/// The places of a function just written that are still to be filled, in a
/// script that goes on changing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gaps {
    /// In the order they are in, never empty.
    gaps: Vec<Gap>,
    at: usize,
    /// Where the call ends.
    end: usize,
}

impl Gaps {
    /// Of `written`, once it is in the script from `start`. `None` when it has
    /// nothing to fill.
    pub fn new(written: &Written, start: usize) -> Option<Self> {
        let gaps: Vec<_> = (written.gaps.iter())
            .map(|gap| Gap {
                range: start + gap.range.start..start + gap.range.end,
                parameter: gap.parameter,
            })
            .collect();
        let end = start + written.text.trim_end().len();
        (!gaps.is_empty()).then_some(Self { gaps, at: 0, end })
    }

    /// The one being filled.
    pub fn current(&self) -> &Gap {
        &self.gaps[self.at]
    }

    pub fn place(&self) -> (usize, usize) {
        (self.at, self.gaps.len())
    }

    pub fn ranges(&self) -> impl Iterator<Item = Range<usize>> {
        self.gaps.iter().map(|gap| gap.range.clone())
    }

    pub fn end(&self) -> usize {
        self.end
    }

    /// Go to the next one, or to the one before. False past the last, and
    /// before the first it stays.
    pub fn go(&mut self, forward: bool) -> bool {
        if forward {
            if self.at + 1 == self.gaps.len() {
                return false;
            }
            self.at += 1;
        } else {
            self.at = self.at.saturating_sub(1);
        }
        true
    }

    /// `old` of the script became `new` bytes long. False when it wasn't in the
    /// one being filled: they are no longer where they were.
    pub fn edited(&mut self, old: Range<usize>, new: usize) -> bool {
        let Gap { range, .. } = &mut self.gaps[self.at];
        if old.start < range.start || old.end > range.end {
            return false;
        }
        let moved = |at: usize| at - old.len() + new;
        range.end = moved(range.end);
        for gap in &mut self.gaps[self.at + 1..] {
            gap.range = moved(gap.range.start)..moved(gap.range.end);
        }
        self.end = moved(self.end);
        true
    }

    /// The selection is `selected` now: in another gap, that one is filled.
    /// False out of the call.
    pub fn selected(&mut self, selected: Range<usize>) -> bool {
        let holds = |gap: &Gap| gap.range.start <= selected.start && selected.end <= gap.range.end;
        if !holds(self.current())
            && let Some(at) = self.gaps.iter().position(holds)
        {
            self.at = at;
        }
        self.gaps[0].range.start <= selected.start && selected.end <= self.end
    }
}
