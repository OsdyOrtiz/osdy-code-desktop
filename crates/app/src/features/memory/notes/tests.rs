//! An Engram that the test plays: it answers as 3.9 was seen to, from memory,
//! and writes down what it is asked. The person's is never reached.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use super::*;

#[derive(Default)]
struct Held {
    version: String,
    /// Everything fails from then on, as if it stopped.
    stops_after: Option<String>,
    rows: Vec<Value>,
    next: i64,
    asked: Vec<(String, String, Value)>,
    over: bool,
}

pub(crate) struct Played {
    at: SocketAddr,
    held: Arc<Mutex<Held>>,
    serving: Option<JoinHandle<()>>,
}

impl Drop for Played {
    fn drop(&mut self) {
        self.held.lock().unwrap().over = true;
        let _ = TcpStream::connect(self.at);
        let _ = self.serving.take().unwrap().join();
    }
}

impl Played {
    pub(crate) fn new(version: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let held = Arc::new(Mutex::new(Held {
            version: version.into(),
            ..Held::default()
        }));
        let of = held.clone();
        let serving = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if of.lock().unwrap().over {
                    return;
                }
                let _ = serve(stream.unwrap(), &of);
            }
        });
        Self {
            at,
            held,
            serving: Some(serving),
        }
    }

    pub(crate) fn engram(&self) -> Engram {
        Engram::at(format!("http://{}", self.at))
    }

    pub(crate) fn add(&self, project: &str, topic_key: &str, title: &str, content: &str) -> i64 {
        let body = json!({
            "project": project, "topic_key": topic_key, "title": title, "content": content,
        });
        let mut held = self.held.lock().unwrap();
        held.save(&body)
    }

    /// `(topic_key, title, content)` of a project, oldest first.
    pub(crate) fn rows(&self, project: &str) -> Vec<(String, String, String)> {
        let held = self.held.lock().unwrap();
        let of = held.rows.iter().filter(|row| row["project"] == project);
        let text = |row: &Value, name: &str| row[name].as_str().unwrap().to_owned();
        of.map(|row| {
            (
                text(row, "topic_key"),
                text(row, "title"),
                text(row, "content"),
            )
        })
        .collect()
    }

    /// What was asked with each of the methods that change something.
    pub(crate) fn writes(&self) -> Vec<(String, String, Value)> {
        let held = self.held.lock().unwrap();
        let writes = held.asked.iter().filter(|(method, ..)| method != "GET");
        writes.cloned().collect()
    }

    pub(crate) fn asked(&self) -> usize {
        self.held.lock().unwrap().asked.len()
    }

    /// It stops answering once it is asked for that.
    pub(crate) fn stop_after(&self, request: &str) {
        self.held.lock().unwrap().stops_after = Some(request.into());
    }
}

fn serve(stream: TcpStream, held: &Mutex<Held>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(of) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = of.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
    let mut held = held.lock().unwrap();
    held.asked.push((method.into(), path.into(), body.clone()));
    if held.stops_after.as_deref() == Some("") {
        return Ok(());
    }
    let (status, answer) = held.answer(method, path, &body);
    if held.stops_after.as_deref() == Some(&format!("{method} {path}")) {
        held.stops_after = Some(String::new());
        return Ok(());
    }
    let answer = answer.to_string();
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}",
        answer.len()
    )
}

impl Held {
    /// The same topic, or the same title and text, is the same one.
    fn save(&mut self, body: &Value) -> i64 {
        let day = format!("2027-01-02 10:00:{:02}", self.next);
        let of = |row: &&mut Value| row["project"] == body["project"];
        let mut rows = self.rows.iter_mut().filter(of);
        if let Some(row) = rows.find(|row| row["topic_key"] == body["topic_key"]) {
            (row["title"], row["content"]) = (body["title"].clone(), body["content"].clone());
            return row["id"].as_i64().unwrap();
        }
        let same =
            |row: &&Value| row["title"] == body["title"] && row["content"] == body["content"];
        if let Some(row) = self.rows.iter().find(same) {
            return row["id"].as_i64().unwrap();
        }
        self.next += 1;
        let mut row = body.clone();
        (row["id"], row["updated_at"]) = (self.next.into(), day.into());
        self.rows.push(row);
        self.next
    }

    fn answer(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let asked = |name: &str| {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            let found = pairs.find(|(key, _)| *key == name);
            found.map(|(_, value)| value.replace("%20", " "))
        };
        let id = route.strip_prefix("/observations/");
        let id = id.and_then(|id| id.parse::<i64>().ok());
        let at = (self.rows.iter()).position(|row| row["id"].as_i64() == id);
        match (method, route) {
            ("GET", "/health") => (200, json!({ "version": self.version })),
            ("GET", "/projects") => {
                let mut names: Vec<_> =
                    self.rows.iter().map(|row| row["project"].clone()).collect();
                names.dedup();
                let names: Vec<_> = names
                    .into_iter()
                    .map(|name| json!({ "name": name }))
                    .collect();
                (200, json!({ "projects": names }))
            }
            ("POST", "/sessions") => (201, json!({ "status": "created" })),
            ("POST", "/observations") => (201, json!({ "id": self.save(body), "status": "saved" })),
            ("GET", "/observations/recent" | "/search") => {
                let project = asked("project").unwrap();
                let of = self
                    .rows
                    .iter()
                    .rev()
                    .filter(|row| row["project"] == project.as_str());
                let of: Vec<_> = of.collect();
                if of.is_empty() {
                    return (
                        404,
                        json!({ "code": "unknown_project", "error": "not found" }),
                    );
                }
                let wanted = asked("q").unwrap_or_default();
                let has = |row: &&&Value| {
                    let text = row.to_string();
                    wanted.is_empty() || wanted.split(' ').any(|word| text.contains(word))
                };
                (200, of.iter().filter(has).copied().cloned().collect())
            }
            (_, _) if at.is_none() => (404, json!({ "error": "observation not found" })),
            ("GET", _) => (200, self.rows[at.unwrap()].clone()),
            (_, _)
                if asked("expected_project")
                    != self.rows[at.unwrap()]["project"].as_str().map(Into::into) =>
            {
                (
                    409,
                    json!({ "error": "expected_project does not match observation owner" }),
                )
            }
            ("DELETE", _) => (200, self.rows.remove(at.unwrap())),
            _ => {
                let row = &mut self.rows[at.unwrap()];
                (row["title"], row["content"]) = (body["title"].clone(), body["content"].clone());
                (200, row.clone())
            }
        }
    }
}

fn draft(topic: &str, text: &str) -> Draft {
    Draft {
        about: About::Preference,
        title: topic.into(),
        content: text.into(),
        topic_key: format!("preference/{topic}"),
    }
}

fn put(engram: &Engram, draft: &Draft) -> Result<Saved, Unsaved> {
    let all = read(engram).unwrap();
    save(engram, Path::new("/the/app"), &all, draft)
}

fn refused(saved: Result<Saved, Unsaved>) -> &'static str {
    match saved {
        Err(Unsaved::No(why)) => why,
        Err(Unsaved::Unknown) => "unknown",
        Ok(_) => "saved",
    }
}

#[test]
fn a_note_is_saved_replaced_and_each_undone() {
    let played = Played::new("3.9.0");
    let engram = played.engram();
    assert_eq!(read(&engram).unwrap(), []);
    let first = put(&engram, &draft("fechas", "ISO")).ok().unwrap();
    let second = put(&engram, &draft("fechas", "dd/mm")).ok().unwrap();
    assert!(!first.replaced() && second.replaced());
    let text = || -> Vec<_> {
        let rows = played.rows(PROJECT).into_iter();
        rows.map(|(_, _, text)| text).collect()
    };
    assert_eq!(text(), ["dd/mm"]);
    // The first one isn't there to undo any more.
    assert_eq!(undo(&engram, &first), Err(CHANGED));
    assert_eq!(undo(&engram, &second), Ok(()));
    assert_eq!(text(), ["ISO"]);
    assert_eq!(undo(&engram, &first), Ok(()));
    assert_eq!(text(), [""; 0]);
    assert_eq!(undo(&engram, &first), Ok(()), "gone already");
    // A folder of ours: Engram would take the one it was started in.
    let (_, _, session) = &played.writes()[0];
    assert_eq!(session["directory"], "/the/app");
}

/// Engram says "saved" for a note it took for another.
#[test]
fn what_engram_has_decides_whether_it_was_saved() {
    let played = Played::new("3.9.0");
    let engram = played.engram();
    put(&engram, &draft("fechas", "ISO")).ok().unwrap();
    let mut same = draft("otra", "ISO");
    same.title = "fechas".into();
    assert_eq!(refused(put(&engram, &same)), REPEATED);
    assert_eq!(played.rows(PROJECT).len(), 1);

    // It saved it and stopped before saying so.
    played.stop_after("POST /observations");
    assert_eq!(refused(put(&engram, &draft("b", "B"))), "unknown");
    assert!(matches!(read(&engram), Err(DOWN)));
}

#[test]
fn an_engram_that_is_old_or_gone_is_no_memory() {
    for (version, why) in [
        ("3.9.0", None),
        ("v4.0", None),
        ("3.8.2", Some(OLD)),
        ("dev", Some(OLD)),
    ] {
        let played = Played::new(version);
        assert_eq!(check(&played.engram()).err(), why, "{version}");
        assert_eq!(projects(&played.engram()).err(), why, "{version}");
    }
    assert_eq!(check(&Engram::at(String::new())), Err(DOWN));
}

#[test]
fn another_project_is_only_read() {
    let played = Played::new("3.9.0");
    let engram = played.engram();
    played.add("mi app", "a", "Estados", "3 = anulado");
    played.add("mi app", "b", "Fechas", "ISO");
    played.add(PROJECT, "preference/a", "a", "OURS");
    assert_eq!(projects(&engram).unwrap(), ["mi app"]);
    let found = |search: Option<&str>| match look_in(&engram, "mi app", search) {
        Linked::Found(found) => found.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!((found(None), found(Some("anulado x"))), (2, 1));
    assert_eq!(look_in(&engram, "gone", None), Linked::Gone);
    assert_eq!(
        look_in(&Engram::at(String::new()), "mi app", None),
        Linked::Failed
    );
    assert!(played.writes().is_empty());
}

/// Against a real one, started for this with a folder and a port of its own:
/// `ENGRAM_DATA_DIR=$(mktemp -d) engram serve 17439`, and its address in
/// `OSDY_ENGRAM_DISPOSABLE`.
#[test]
#[ignore = "needs an Engram started for it"]
fn real_engram() {
    let engram = Engram::at(std::env::var("OSDY_ENGRAM_DISPOSABLE").unwrap());
    assert!(read(&engram).unwrap().is_empty(), "it isn't a new one");
    let folder = std::env::temp_dir();
    let long = gentle_core::sql::agent::memory::PREFERENCES;
    for at in 0..long {
        let all = read(&engram).unwrap();
        let text = format!("Text {at}, with ñ and <b> & \"quotes\"\n\nA preference");
        let saved = save(
            &engram,
            &folder,
            &all,
            &draft(&format!("ñandú-{at}"), &text),
        );
        assert_eq!(refused(saved), "saved", "{at}");
    }
    assert_eq!(read(&engram).unwrap().len(), long, "read whole");
    let first = put(&engram, &draft("ñandú-0", "Otro")).ok().unwrap();
    assert!(first.replaced());
    assert_eq!(undo(&engram, &first), Ok(()));
    assert_eq!(undo(&engram, &first), Err(CHANGED));
    let mut same = draft(
        "otra",
        "Text 1, with ñ and <b> & \"quotes\"\n\nA preference",
    );
    same.title = "ñandú-1".into();
    assert_eq!(refused(put(&engram, &same)), REPEATED);
    let new = put(&engram, &draft("nueva", "Nueva")).ok().unwrap();
    assert_eq!(undo(&engram, &new), Ok(()));
    assert_eq!(undo(&engram, &new), Ok(()));
    assert_eq!(read(&engram).unwrap().len(), long);
    assert_eq!(projects(&engram).unwrap(), [""; 0]);
    assert_eq!(look_in(&engram, "nothing", Some("a")), Linked::Gone);
    match look_in(&engram, PROJECT, Some("quotes ñ* \"x")) {
        Linked::Found(found) => assert!(!found.is_empty()),
        other => panic!("{other:?}"),
    }
}
