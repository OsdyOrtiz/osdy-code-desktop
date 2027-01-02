//! Saved connections: everything about a server except its password, which
//! only ever goes to the system's credential store.

use super::agent::memory::PROJECT;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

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
    /// What it is marked as when it isn't production, which wins over this.
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "Option::is_none"
    )]
    pub environment: Option<Environment>,
    /// Only when it isn't its environment's own.
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<Tone>,
    /// The Engram project whose memory the assistant may also read here; see
    /// [`Self::memory_project`].
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "Option::is_none"
    )]
    pub memory_project: Option<String>,
}

/// What a server is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    /// Saved as `production`, which every version of the app reads.
    #[serde(skip)]
    Production,
    Testing,
    Development,
}

/// The color of an environment that isn't production, which is always red.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Green,
    Teal,
    Blue,
    Purple,
    None,
}

impl Environment {
    /// Without choosing one.
    pub fn tone(self) -> Tone {
        match self {
            Self::Production => Tone::None,
            Self::Testing => Tone::Green,
            Self::Development => Tone::Blue,
        }
    }
}

/// A value this version doesn't know is as none at all, and doesn't cost the
/// connection.
fn known<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).ok())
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

    /// Never the assistant's own, whose notes are each of one database.
    pub fn memory_project(&self) -> Option<&str> {
        let project = self.memory_project.as_deref()?.trim();
        (!project.is_empty() && !project.eq_ignore_ascii_case(PROJECT)).then_some(project)
    }

    pub fn environment(&self) -> Option<Environment> {
        if self.production {
            Some(Environment::Production)
        } else {
            self.environment
        }
    }

    /// Of its environment, when that isn't production.
    pub fn tone(&self) -> Tone {
        let own = self.environment().map_or(Tone::None, Environment::tone);
        match self.environment() {
            None | Some(Environment::Production) => own,
            Some(_) => self.color.unwrap_or(own),
        }
    }

    pub fn mark(&mut self, environment: Option<Environment>, tone: Tone) {
        self.production = environment == Some(Environment::Production);
        self.environment = environment.filter(|_| !self.production);
        self.color = self
            .environment
            .filter(|of| of.tone() != tone)
            .map(|_| tone);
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

/// The product that `version` is, as its server tells it ("16.0.4115.5
/// Developer Edition (64-bit)"): "SQL Server 2022", or the number when this
/// version of the app doesn't know it.
pub fn product(version: &str) -> String {
    // Its number stays at 12.
    if version.contains("Azure") {
        return "Azure SQL".into();
    }
    let number = version.split_whitespace().next().unwrap_or_default();
    let mut parts = number.split('.');
    let (major, minor) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let year = match (major, minor) {
        ("10", "50") => "2008 R2",
        ("10", _) => "2008",
        ("11", _) => "2012",
        ("12", _) => "2014",
        ("13", _) => "2016",
        ("14", _) => "2017",
        ("15", _) => "2019",
        ("16", _) => "2022",
        ("17", _) => "2025",
        _ => return number.to_owned(),
    };
    format!("SQL Server {year}")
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
            environment: None,
            color: None,
            memory_project: None,
        }
    }

    /// What the app before environments had, whose derived reading ignores
    /// the keys it doesn't know.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Before {
        id: String,
        #[serde(default)]
        name: String,
        server: String,
        auth: Auth,
        #[serde(default)]
        database: String,
        #[serde(default)]
        encryption: Encryption,
        #[serde(default)]
        trust_certificate: bool,
        #[serde(default)]
        production: bool,
    }

    fn marked(environment: Option<Environment>, tone: Tone) -> Connection {
        let mut connection = connection("db");
        connection.mark(environment, tone);
        connection
    }

    #[test]
    fn an_older_file_keeps_its_production_mark_and_an_older_app_reads_the_new_one() {
        use Environment::*;
        for (production, environment) in [(true, Some(Production)), (false, None)] {
            let old = Before {
                id: "1".into(),
                name: String::new(),
                server: "db".into(),
                auth: Auth::Windows,
                database: String::new(),
                encryption: Encryption::Mandatory,
                trust_certificate: false,
                production,
            };
            let now = parse(&serde_json::to_string(&[old]).unwrap()).unwrap();
            assert_eq!(now[0].production, production);
            assert_eq!(now[0].environment(), environment);
        }
        for (environment, tone) in [
            (Some(Production), Tone::None),
            (Some(Testing), Tone::Green),
            (Some(Testing), Tone::None),
            (Some(Development), Tone::Purple),
            (None, Tone::None),
        ] {
            let new = marked(environment, tone);
            let json = serde_json::to_string(&[&new]).unwrap();
            assert_eq!(parse(&json).unwrap(), std::slice::from_ref(&new));
            assert_eq!((new.environment(), new.tone()), (environment, tone));
            let before: Vec<Before> = serde_json::from_str(&json).unwrap();
            assert_eq!(before[0].production, environment == Some(Production));
        }
    }

    #[test]
    fn only_a_color_that_was_chosen_is_saved_and_production_has_none() {
        let keys = |connection: &Connection| {
            let value = serde_json::to_value(connection).unwrap();
            let key = |name: &str| value.get(name).and_then(|v| v.as_str().map(str::to_owned));
            (key("environment"), key("color"))
        };
        let testing = Some(Environment::Testing);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(keys(&marked(testing, Tone::Green)), (some("testing"), None));
        assert_eq!(
            keys(&marked(testing, Tone::Teal)),
            (some("testing"), some("teal"))
        );
        let production = marked(Some(Environment::Production), Tone::Teal);
        assert_eq!(keys(&production), (None, None));
        assert_eq!(keys(&marked(None, Tone::Teal)), (None, None));
    }

    #[test]
    fn a_mark_this_version_does_not_know_is_the_default() {
        let read = |more: &str| {
            let json = format!(r#"[{{"id":"1","server":"x","auth":{{"kind":"windows"}},{more}}}]"#);
            let found = parse(&json).unwrap().remove(0);
            (found.environment(), found.tone())
        };
        let testing = Some(Environment::Testing);
        for color in [r#""orange""#, "7", "null"] {
            let more = format!(r#""environment":"testing","color":{color}"#);
            assert_eq!(read(&more), (testing, Tone::Green), "{color}");
        }
        assert_eq!(read(r#""environment":"staging""#), (None, Tone::None));
        // Production wins, whatever else it says.
        let both = r#""production":true,"environment":"testing","color":"teal""#;
        assert_eq!(read(both), (Some(Environment::Production), Tone::None));
    }

    #[test]
    fn a_memory_project_is_only_saved_when_chosen_and_an_older_app_ignores_it() {
        let none = connection("db");
        let json = serde_json::to_string(&none).unwrap();
        assert!(!json.contains("memory_project"), "{json}");
        let chosen = Connection {
            memory_project: Some("mi app".into()),
            ..none.clone()
        };
        let json = serde_json::to_string(&[&chosen]).unwrap();
        let read = parse(&json).unwrap();
        assert_eq!(read, std::slice::from_ref(&chosen));
        assert_eq!(read[0].memory_project(), Some("mi app"));
        assert!(serde_json::from_str::<Vec<Before>>(&json).is_ok());
        // A value of another kind doesn't cost the connection; its own project
        // isn't one to choose.
        let of = |value: &str| {
            let json = json.replace("\"mi app\"", value);
            parse(&json).unwrap()[0].memory_project().map(str::to_owned)
        };
        for value in ["7", "\" \"", "\"Osdy-SQL-Management\""] {
            assert_eq!(of(value), None, "{value}");
        }
    }

    #[test]
    fn a_version_is_told_by_its_product() {
        for (version, name) in [
            ("16.0.4115.5 Developer Edition (64-bit)", "SQL Server 2022"),
            ("10.50.6000.34 Express Edition", "SQL Server 2008 R2"),
            ("10.0.1600.22 Standard Edition", "SQL Server 2008"),
            ("12.0.2000.8 SQL Azure", "Azure SQL"),
            ("19.0.100.1 Developer Edition", "19.0.100.1"),
            ("", ""),
        ] {
            assert_eq!(product(version), name, "{version}");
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
