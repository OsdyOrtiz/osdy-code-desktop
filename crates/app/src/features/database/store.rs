//! `database-connections.json`, the saved connections, and their passwords,
//! which only go to the system's credential store: never a file. An entry of its
//! own in that list, `{"intro": "query"}`, is the last opening shown over them:
//! not a connection, so a version that doesn't know it skips it. So is each
//! `{"detached": …}`: a database this app detached, and where its files are.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use gentle_core::sql::connection::{Auth, Connection, parse};
use gentle_core::sql::scripts::{DatabaseFile, same_path};
use gpui_kit::{App, Task};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::shared::data_dir;

/// The keys of the entries that aren't connections.
const INTRO: &str = "intro";
const DETACHED: &str = "detached";
/// The databases kept of a connection.
const MOST_DETACHED: usize = 10;

/// A database that was detached from here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detached {
    /// The connection's id, and the server it was for then.
    pub connection: String,
    pub server: String,
    pub database: String,
    /// On the server, the primary one first.
    pub files: Vec<DatabaseFile>,
    /// In ms since 1970.
    pub at: i64,
}

impl Detached {
    pub fn primary(&self) -> &str {
        self.files.first().map_or("", |file| &file.path)
    }

    fn is_of(&self, connection: &Connection) -> bool {
        self.connection == connection.id && self.server == connection.server
    }
}

pub fn path() -> Result<PathBuf> {
    let dir = data_dir::app().context("this system has no data directory")?;
    Ok(dir.join("database-connections.json"))
}

/// Apply `change` to the list as it is on disk now, so two panes don't undo
/// each other, and return the saved list.
pub fn update(path: &Path, change: impl FnOnce(&mut Vec<Connection>)) -> Result<Vec<Connection>> {
    let mut connections = load(path)?;
    change(&mut connections);
    save(path, &connections)?;
    Ok(connections)
}

/// A missing file is an empty list; one that can't be read is an error.
pub fn load(path: &Path) -> Result<Vec<Connection>> {
    parse(&read(path)?).with_context(|| path.display().to_string())
}

fn read(path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok("[]".into()),
        read => read.with_context(|| path.display().to_string()),
    }
}

/// Every entry as it is, connections or not.
fn entries(path: &Path) -> Result<Vec<Value>> {
    serde_json::from_str(&read(path)?).with_context(|| path.display().to_string())
}

/// The name of the last opening shown over the list, whatever it says.
pub fn last_intro(path: &Path) -> Option<String> {
    let entries = entries(path).ok()?;
    let name = entries.iter().find_map(|entry| entry.get(INTRO))?;
    name.as_str().map(Into::into)
}

/// Every other entry stays as it is.
pub fn keep_intro(path: &Path, name: &str) -> Result<()> {
    let mut entries = entries(path)?;
    entries.retain(|entry| entry.get(INTRO).is_none());
    entries.push(json!({ INTRO: name }));
    write(path, &entries)
}

/// `None` for any other entry.
fn as_detached(entry: &Value) -> Option<Detached> {
    serde_json::from_value(entry.get(DETACHED)?.clone()).ok()
}

/// What was detached through a connection, the last first; nothing from a file
/// that can't be read.
pub fn recently_detached(path: &Path, of: &Connection) -> Vec<Detached> {
    let entries = entries(path).unwrap_or_default();
    let found = entries.iter().rev().filter_map(as_detached);
    found.filter(|one| one.is_of(of)).collect()
}

/// The last ones of each connection, one for each database.
pub fn keep_detached(path: &Path, new: Detached) -> Result<()> {
    let mut entries = entries(path)?;
    let same = |one: &Detached| one.connection == new.connection && one.server == new.server;
    let name = new.database.to_lowercase();
    entries.retain(|entry| {
        let old = as_detached(entry).filter(same);
        old.is_none_or(|old| old.database.to_lowercase() != name)
    });
    let of = |entry: &Value| as_detached(entry).is_some_and(|one| same(&one));
    let count = entries.iter().filter(|entry| of(entry)).count();
    for _ in MOST_DETACHED..=count {
        if let Some(oldest) = entries.iter().position(of) {
            entries.remove(oldest);
        }
    }
    entries.push(json!({ DETACHED: new }));
    write(path, &entries)
}

/// A database is on the server again, with this `name` or from this `primary`
/// file.
pub fn forget_detached(path: &Path, of: &Connection, name: &str, primary: &str) -> Result<()> {
    let mut entries = entries(path)?;
    let before = entries.len();
    let name = name.to_lowercase();
    entries.retain(|entry| {
        let old = as_detached(entry).filter(|one| one.is_of(of));
        old.is_none_or(|old| {
            old.database.to_lowercase() != name && !same_path(old.primary(), primary)
        })
    });
    if entries.len() == before {
        return Ok(());
    }
    write(path, &entries)
}

/// The connections, leaving the last opening where it is, and what was detached
/// through the ones that stay.
fn save(path: &Path, connections: &[Connection]) -> Result<()> {
    let stays = |one: Detached| connections.iter().any(|c| c.id == one.connection);
    let others = entries(path)?.into_iter();
    let others =
        others.filter(|entry| entry.get(INTRO).is_some() || as_detached(entry).is_some_and(stays));
    let own = connections.iter().map(serde_json::to_value);
    let mut entries = own.collect::<Result<Vec<_>, _>>()?;
    entries.extend(others);
    write(path, &entries)
}

/// Written to a sibling and renamed over. Never for a file that couldn't be
/// read: it may still be recovered by hand.
fn write(path: &Path, entries: &[Value]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(entries)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json)
        .and_then(|()| std::fs::rename(&temp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })?;
    Ok(())
}

/// The credential store's item for a connection's password.
fn item(id: &str) -> String {
    format!("osdy-code-database/{id}")
}

/// Where a password is for, and whose: saved with it as the item's user. A
/// server has no spaces, so the two can't be confused.
fn destination(connection: &Connection) -> String {
    let user = match &connection.auth {
        Auth::Sql { user } => user,
        Auth::Windows => "",
    };
    format!("{} {user}", connection.server)
}

/// The password of a `saved` item, if it is for `connection` as it is now: its
/// file could have been edited to send it to another server.
fn password_for(connection: &Connection, saved: (String, Vec<u8>)) -> Option<Vec<u8>> {
    let (whose, password) = saved;
    (whose == destination(connection)).then_some(password)
}

/// `None` when none is saved for its user and server.
pub fn read_password(connection: &Connection, cx: &App) -> Task<Result<Option<String>>> {
    let read = cx.read_credentials(&item(&connection.id));
    let connection = connection.clone();
    cx.background_executor().spawn(async move {
        let saved = read.await?;
        let Some(bytes) = saved.and_then(|saved| password_for(&connection, saved)) else {
            return Ok(None);
        };
        // The conversion's own error carries the bytes.
        let password = String::from_utf8(bytes);
        password
            .map(Some)
            .map_err(|_| anyhow!("the saved password is not text"))
    })
}

pub fn write_password(connection: &Connection, password: String, cx: &App) -> Task<Result<()>> {
    let (item, whose) = (item(&connection.id), destination(connection));
    let read = cx.read_credentials(&item);
    cx.spawn(async move |cx| {
        // Linux keeps an item per user: the one of another would stay beside it.
        if read.await?.is_some_and(|(user, _)| user != whose) {
            cx.update(|cx| cx.delete_credentials(&item)).await?;
        }
        cx.update(|cx| cx.write_credentials(&item, &whose, password.as_bytes()))
            .await
    })
}

/// Nothing saved is not an error, though the systems' own delete says so.
pub fn delete_password(id: &str, cx: &App) -> Task<Result<()>> {
    let item = item(id);
    let read = cx.read_credentials(&item);
    cx.spawn(async move |cx| {
        if read.await?.is_none() {
            return Ok(());
        }
        cx.update(|cx| cx.delete_credentials(&item)).await
    })
}

#[cfg(test)]
mod tests {
    use gentle_core::sql::connection::Encryption;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("osdy-database-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn connection(id: &str) -> Connection {
        Connection {
            id: id.into(),
            name: "Ventas".into(),
            server: "db.example.com,1433".into(),
            auth: Auth::Sql { user: "sa".into() },
            database: String::new(),
            encryption: Encryption::Mandatory,
            trust_certificate: true,
            production: true,
            environment: None,
            color: None,
            memory_project: None,
        }
    }

    #[test]
    fn saved_connections_come_back_and_none_is_an_empty_list() {
        let dir = Folder::new("saved");
        let path = dir.0.join("data").join("database-connections.json");
        assert_eq!(load(&path).unwrap(), []);
        save(&path, &[connection("a"), connection("b")]).unwrap();
        save(&path, &[connection("b")]).unwrap();
        assert_eq!(load(&path).unwrap(), [connection("b")]);
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "no temporary file is left");
    }

    #[test]
    fn a_saved_password_only_goes_to_the_user_and_server_it_was_saved_for() {
        let of = connection("a");
        let saved = || (destination(&of), b"s3cret-word".to_vec());
        let given = |to: &Connection| password_for(to, saved()).is_some();
        assert_eq!(destination(&of), "db.example.com,1433 sa");
        assert!(given(&of));
        // What the password isn't about can change.
        let renamed = Connection {
            name: "Otra".into(),
            database: "ventas".into(),
            ..of.clone()
        };
        assert!(given(&renamed));
        let server = Connection {
            server: "evil.example.com".into(),
            ..of.clone()
        };
        let user = Connection {
            auth: Auth::Sql { user: "ana".into() },
            ..of.clone()
        };
        let windows = Connection {
            auth: Auth::Windows,
            ..of.clone()
        };
        assert!(!given(&server) && !given(&user) && !given(&windows));
        // The two parts can't run into each other.
        let at = |user: &str, server: &str| {
            destination(&Connection {
                auth: Auth::Sql { user: user.into() },
                server: server.into(),
                ..of.clone()
            })
        };
        assert_ne!(at("ana@a", "b"), at("ana", "a@b"));
    }

    #[test]
    fn the_last_opening_is_kept_beside_the_connections() {
        let dir = Folder::new("intro");
        let path = dir.0.join("database-connections.json");
        assert_eq!(last_intro(&path), None);
        keep_intro(&path, "query").unwrap();
        assert_eq!(last_intro(&path).as_deref(), Some("query"));
        assert_eq!(load(&path).unwrap(), []);

        // A file from before it, with an entry only another version reads.
        let other = json!({ "id": "9", "server": "x", "auth": { "kind": "entra" } });
        let old = [
            serde_json::to_value(connection("a")).unwrap(),
            other.clone(),
        ];
        std::fs::write(&path, serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(last_intro(&path), None);
        keep_intro(&path, "query").unwrap();
        keep_intro(&path, "join").unwrap();
        let kept = [old[0].clone(), other, json!({ "intro": "join" })];
        assert_eq!(entries(&path).unwrap(), kept);

        // Saving a connection leaves it there.
        let list = update(&path, |list| list.push(connection("b"))).unwrap();
        assert_eq!(list, [connection("a"), connection("b")]);
        assert_eq!(load(&path).unwrap(), list);
        assert_eq!(last_intro(&path).as_deref(), Some("join"));

        // A value that isn't a name is replaced.
        std::fs::write(&path, r#"[{"intro":{"a":1}}]"#).unwrap();
        assert_eq!(last_intro(&path), None);
        keep_intro(&path, "query").unwrap();
        assert_eq!(entries(&path).unwrap(), [json!({ "intro": "query" })]);
    }

    fn detached(connection: &str, database: &str, at: i64) -> Detached {
        let file = |path: String, is_log| DatabaseFile { path, is_log };
        Detached {
            connection: connection.into(),
            server: "db.example.com,1433".into(),
            database: database.into(),
            files: vec![
                file(format!("D:\\{database}.mdf"), false),
                file(format!("L:\\{database}.ldf"), true),
            ],
            at,
        }
    }

    #[test]
    fn what_was_detached_is_kept_beside_the_connections() {
        let dir = Folder::new("detached");
        let path = dir.0.join("database-connections.json");
        let names = |of: &str| -> Vec<(String, i64)> {
            let found = recently_detached(&path, &connection(of)).into_iter();
            found.map(|one| (one.database, one.at)).collect()
        };
        // A file from before it, with an entry only another version reads.
        let other = json!({ "id": "9", "server": "x", "auth": { "kind": "entra" } });
        let old = [
            serde_json::to_value(connection("a")).unwrap(),
            other.clone(),
            json!({ "intro": "query" }),
        ];
        std::fs::write(&path, serde_json::to_string(&old).unwrap()).unwrap();
        assert_eq!(names("a"), []);
        keep_detached(&path, detached("a", "ventas", 1)).unwrap();
        keep_detached(&path, detached("b", "ventas", 2)).unwrap();
        keep_detached(&path, detached("a", "leasing", 3)).unwrap();
        keep_detached(&path, detached("a", "Ventas", 4)).unwrap();
        let of = |name: &str, at| (name.to_owned(), at);
        assert_eq!(names("a"), [of("Ventas", 4), of("leasing", 3)]);
        assert_eq!(names("b"), [of("ventas", 2)]);
        let found = recently_detached(&path, &connection("a"));
        assert_eq!(found[1], detached("a", "leasing", 3));
        assert_eq!(entries(&path).unwrap()[..3], old);

        // The opening and the connections leave it there; the connection's own
        // goes with it.
        keep_intro(&path, "join").unwrap();
        update(&path, |list| list.push(connection("b"))).unwrap();
        assert_eq!((names("a").len(), names("b").len()), (2, 1));
        assert_eq!(last_intro(&path).as_deref(), Some("join"));
        update(&path, |list| list.retain(|c| c.id != "b")).unwrap();
        assert_eq!((names("a").len(), names("b").len()), (2, 0));
        // The same connection on another server now.
        let moved = Connection {
            server: "other".into(),
            ..connection("a")
        };
        assert_eq!(recently_detached(&path, &moved), []);

        // Attached: by its file, under any name, or by its name.
        forget_detached(&path, &connection("a"), "otra", "d:\\LEASING.mdf").unwrap();
        assert_eq!(names("a"), [of("Ventas", 4)]);
        forget_detached(&path, &connection("a"), "ventas", "E:\\x.mdf").unwrap();
        assert_eq!(names("a"), []);

        for at in 0..12 {
            keep_detached(&path, detached("a", &format!("d{at}"), at)).unwrap();
        }
        assert_eq!(names("a").len(), 10);
        assert_eq!((names("a")[0].1, names("a")[9].1), (11, 2));
        // One that isn't as it should costs only itself.
        let mut all = entries(&path).unwrap();
        all.push(json!({ "detached": { "database": 1 } }));
        write(&path, &all).unwrap();
        assert_eq!(names("a").len(), 10);
    }

    #[test]
    fn a_damaged_file_is_an_error_and_is_not_overwritten() {
        let dir = Folder::new("damaged");
        let path = dir.0.join("database-connections.json");
        std::fs::write(&path, "[{\"id\":").unwrap();
        assert!(load(&path).is_err());
        assert!(save(&path, &[connection("a")]).is_err());
        assert_eq!(last_intro(&path), None);
        assert!(keep_intro(&path, "query").is_err());
        assert_eq!(recently_detached(&path, &connection("a")), []);
        assert!(keep_detached(&path, detached("a", "ventas", 1)).is_err());
        assert!(forget_detached(&path, &connection("a"), "ventas", "").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[{\"id\":");
    }
}
