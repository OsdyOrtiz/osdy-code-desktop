//! Saved connections: everything about a server except its password, which
//! only ever goes to the system's credential store.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// Names its password in the credential store; never changes.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// `host`, `host,port` or `host\instance`.
    pub server: String,
    pub auth: Auth,
    /// Empty: the login's default.
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub encryption: Encryption,
    /// Accept a certificate this computer can't verify (a self-signed one).
    #[serde(default)]
    pub trust_certificate: bool,
    /// Ask before running anything that isn't only reading.
    #[serde(default)]
    pub production: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Auth {
    Sql {
        user: String,
    },
    /// Windows / Active Directory: the signed-in user, or the Kerberos ticket
    /// on macOS and Linux.
    Windows,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encryption {
    /// Only if the server asks for it.
    Optional,
    #[default]
    Mandatory,
    /// TDS 8.0, SQL Server 2022 and Azure.
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    Server,
    Port,
    User,
}

impl Connection {
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.server
        } else {
            &self.name
        }
    }

    /// The connection as it is saved: trimmed, and `host:port` as SQL Server
    /// writes it, `host,port`.
    pub fn checked(mut self) -> Result<Self, Invalid> {
        self.name = self.name.trim().to_owned();
        self.database = self.database.trim().to_owned();
        self.server = server(&self.server)?;
        if let Auth::Sql { user } = &mut self.auth {
            *user = user.trim().to_owned();
            if user.is_empty() {
                return Err(Invalid::User);
            }
        }
        Ok(self)
    }
}

fn server(text: &str) -> Result<String, Invalid> {
    let text = text.trim();
    let text = text
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("tcp:"))
        .map_or(text, |_| &text[4..]);
    // More than one colon is an IPv6 address.
    let text = if text.matches(':').count() == 1 {
        text.replace(':', ",")
    } else {
        text.to_owned()
    };
    let (host, port) = match text.split_once(',') {
        Some((host, port)) => (host.trim(), Some(port.trim())),
        None => (text.as_str(), None),
    };
    if host.is_empty() || host.contains([';', '=', ' ', '/', '\'', '"']) {
        return Err(Invalid::Server);
    }
    let Some(port) = port else {
        return Ok(host.to_owned());
    };
    match port.parse::<u16>() {
        Ok(port) if port > 0 => Ok(format!("{host},{port}")),
        _ => Err(Invalid::Port),
    }
}

/// The saved list. One entry this version can't read is skipped, not the rest.
pub fn parse(json: &str) -> Result<Vec<Connection>, serde_json::Error> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json)?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(server: &str) -> Connection {
        Connection {
            id: "1".into(),
            name: String::new(),
            server: server.into(),
            auth: Auth::Sql {
                user: " sa ".into(),
            },
            database: String::new(),
            encryption: Encryption::default(),
            trust_certificate: false,
            production: false,
        }
    }

    #[test]
    fn servers_are_saved_as_sql_server_writes_them() {
        for (typed, saved) in [
            (" db.example.com ", "db.example.com"),
            ("10.0.0.4:1433", "10.0.0.4,1433"),
            ("tcp:db , 1434", "db,1434"),
            ("PC\\SQLEXPRESS", "PC\\SQLEXPRESS"),
            ("fe80::1", "fe80::1"),
        ] {
            assert_eq!(connection(typed).checked().unwrap().server, saved);
        }
    }

    #[test]
    fn what_cannot_connect_is_refused() {
        for (server, invalid) in [
            ("", Invalid::Server),
            (",1433", Invalid::Server),
            ("db;Password=x", Invalid::Server),
            ("db,0", Invalid::Port),
            ("db:sql", Invalid::Port),
        ] {
            assert_eq!(connection(server).checked(), Err(invalid), "{server}");
        }
        let mut nobody = connection("db");
        nobody.auth = Auth::Sql { user: " ".into() };
        assert_eq!(nobody.checked(), Err(Invalid::User));
    }

    #[test]
    fn an_entry_from_another_version_does_not_cost_the_others() {
        let good = serde_json::to_string(&connection("db")).unwrap();
        let json = format!(r#"[{{"id":"2","server":"x","auth":{{"kind":"entra"}}}},{good}]"#);
        assert_eq!(parse(&json).unwrap(), [connection("db")]);
        assert!(parse("{").is_err());
    }
}
