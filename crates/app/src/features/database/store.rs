//! `database-connections.json`, the saved connections, and their passwords,
//! which only go to the system's credential store: never a file.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use gentle_core::sql::connection::{Auth, Connection, parse};
use gpui_kit::{App, Task};

use crate::shared::data_dir;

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
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| path.display().to_string()),
    };
    parse(&text).with_context(|| path.display().to_string())
}

/// Written to a sibling and renamed over, and never over a file that can't be
/// read: it may still be recovered by hand.
fn save(path: &Path, connections: &[Connection]) -> Result<()> {
    load(path)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(connections)?;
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
    fn a_damaged_file_is_an_error_and_is_not_overwritten() {
        let dir = Folder::new("damaged");
        let path = dir.0.join("database-connections.json");
        std::fs::write(&path, "[{\"id\":").unwrap();
        assert!(load(&path).is_err());
        assert!(save(&path, &[connection("a")]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[{\"id\":");
    }
}
