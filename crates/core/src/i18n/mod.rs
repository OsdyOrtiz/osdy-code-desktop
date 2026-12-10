//! The interface language: which one the user chose ([`Choice`]), which one
//! that means on this machine ([`Choice::resolve`]) and the Spanish text of
//! an English string ([`tr`]). English text is the key: code keeps writing
//! it, and a string with no translation yet stays in English.

mod es;

/// The key of the choice in the app's settings file.
pub const SETTINGS_KEY: &str = "language";

/// A language the interface is written in.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize,
)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Spanish];

    /// Its id in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Spanish => "es",
        }
    }

    /// Its name in itself, as a language picker shows it.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Spanish => "Español",
        }
    }

    /// The language of a locale tag (`es-AR`, `es_ES.UTF-8`, `en`):
    /// Spanish for any Spanish locale, English for everything else.
    pub fn from_locale(tag: &str) -> Language {
        let primary = tag
            .trim()
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        if primary.eq_ignore_ascii_case("es") {
            Language::Spanish
        } else {
            Language::English
        }
    }
}

/// What the user picked: follow the operating system, or one language.
/// Without a choice the interface is in Spanish.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    System,
    Fixed(Language),
}

impl Default for Choice {
    fn default() -> Self {
        Choice::Fixed(Language::Spanish)
    }
}

impl Choice {
    pub const ALL: [Choice; 3] = [
        Choice::System,
        Choice::Fixed(Language::English),
        Choice::Fixed(Language::Spanish),
    ];

    /// Its value in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Fixed(language) => language.id(),
        }
    }

    /// The saved value; anything missing or unknown is the default.
    pub fn from_id(id: Option<&str>) -> Choice {
        match id.map(str::trim) {
            Some("system") => Choice::System,
            Some("en") => Choice::Fixed(Language::English),
            _ => Choice::default(),
        }
    }

    /// The language shown: the fixed one, or the system locale's
    /// (English when the system's is unknown).
    pub fn resolve(self, system_locale: Option<&str>) -> Language {
        match self {
            Choice::Fixed(language) => language,
            Choice::System => system_locale.map_or(Language::English, Language::from_locale),
        }
    }
}

/// Contents of the locale file shared with agents; only resolved IDs are valid.
pub fn agent_locale_contents(language: Language) -> &'static str {
    language.id()
}

/// `en` in `language`: its translation, or `en` itself when there is none.
pub fn tr(language: Language, en: &str) -> &str {
    match language {
        Language::English => en,
        Language::Spanish => es::lookup(en).unwrap_or(en),
    }
}

/// Fill `{name}` placeholders in the translated template with literal values.
/// Unknown placeholders stay as written, and inserted text is never scanned.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut rendered = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some(index) = remaining.find('{') {
        rendered.push_str(&remaining[..index]);
        remaining = &remaining[index + 1..];
        if let Some((value, rest)) = values.iter().find_map(|(key, value)| {
            let rest = remaining.strip_prefix(key)?.strip_prefix('}')?;
            Some((value, rest))
        }) {
            rendered.push_str(value);
            remaining = rest;
        } else {
            rendered.push('{');
        }
    }
    rendered.push_str(remaining);
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codegraph_registration_copy_preserves_maestro_connection_copy() {
        assert_eq!(
            tr(Language::Spanish, "Installed, not connected to the agent"),
            "Instalado, sin conexión al agente"
        );
        assert_eq!(
            tr(Language::Spanish, "Installed, not registered for the agent"),
            "Instalado, sin registrar para el agente"
        );
    }

    #[test]
    fn spanish_translates_manual_editor_actions_and_browser_status() {
        for (english, spanish) in [
            ("Move up", "Mover arriba"),
            ("Move down", "Mover abajo"),
            ("Delete step", "Eliminar paso"),
            ("Delete step?", "¿Eliminar el paso?"),
            (
                "This deletes the step and its capture. This cannot be undone.",
                "Se eliminarán el paso y su captura. Esta acción no se puede deshacer.",
            ),
            ("Replace capture", "Reemplazar captura"),
            (
                "Could not replace capture.",
                "No se pudo reemplazar la captura.",
            ),
            ("Add capture", "Añadir captura"),
            ("Add capture below", "Añadir captura debajo"),
            ("Download image", "Descargar imagen"),
            ("Duplicate card", "Duplicar tarjeta"),
            (
                "Could not download image.",
                "No se pudo descargar la imagen.",
            ),
            (
                "Could not duplicate card.",
                "No se pudo duplicar la tarjeta.",
            ),
            (
                "Choose a new file name to download the image.",
                "Elige un nombre de archivo nuevo para descargar la imagen.",
            ),
            ("Could not add capture.", "No se pudo añadir la captura."),
            (
                "Choose a valid PNG, JPEG, or WebP within the size limit.",
                "Elige un archivo PNG, JPEG o WebP válido que no supere el límite de tamaño.",
            ),
            (
                "To generate a manual, install Google Chrome, Microsoft Edge, Brave or Chromium.",
                "Para generar un manual, instalá Google Chrome, Microsoft Edge, Brave o Chromium.",
            ),
            (
                "The external manual browser or its page was closed. Use Generate manual to reopen it.",
                "Se cerró el navegador externo del manual o su página. Usá Generar manual para volver a abrirlo.",
            ),
            (
                "The external manual browser did not respond in time.",
                "El navegador externo del manual no respondió a tiempo.",
            ),
            (
                "The manual browser is already in use. Close the other manual browser first.",
                "El navegador del manual ya está en uso. Cerrá primero el otro navegador del manual.",
            ),
            (
                "Could not find the app data directory for the manual browser.",
                "No se encontró la carpeta de datos de la aplicación para el navegador del manual.",
            ),
            (
                "Could not launch the external manual browser: {error}",
                "No se pudo abrir el navegador externo del manual: {error}",
            ),
            (
                "Could not attach to the manual browser page.",
                "No se pudo conectar con la página del navegador del manual.",
            ),
        ] {
            assert_eq!(tr(Language::Spanish, english), spanish);
            assert_eq!(tr(Language::English, english), english);
        }
    }

    #[test]
    fn t14_fill_replaces_only_original_placeholders() {
        assert_eq!(
            fill(
                "{second} — {first}/{first} {unknown} {",
                &[("first", "{second}"), ("second", "{first}")]
            ),
            "{first} — {second}/{second} {unknown} {"
        );
        assert_eq!(
            fill("<>{path}/{pathology}", &[("path", "")]),
            "<>/{pathology}"
        );
        assert_eq!(fill("plain {text}", &[]), "plain {text}");
    }

    #[test]
    fn t14_spanish_setup_preserves_silent_and_pinned_meaning() {
        let actual = [
            tr(
                Language::Spanish,
                "Not set up yet — the first chat would do it silently",
            ),
            tr(
                Language::Spanish,
                "Set up with Gentle AI {recorded}; gentle-pi now pins {pinned}",
            ),
        ];
        assert_eq!(
            actual,
            [
                "Aún sin configurar: el primer chat lo configuraría sin avisar",
                "Configurado con Gentle AI {recorded}; gentle-pi ahora fija la versión en {pinned}",
            ]
        );
    }

    #[test]
    fn spanish_locales_resolve_to_spanish_and_the_rest_to_english() {
        for tag in ["es", "es-AR", "es_ES.UTF-8", "ES-mx", " es-419 "] {
            assert_eq!(Language::from_locale(tag), Language::Spanish, "{tag}");
        }
        for tag in ["en-US", "pt-BR", "", "C", "est", "e"] {
            assert_eq!(Language::from_locale(tag), Language::English, "{tag}");
        }
    }

    #[test]
    fn the_system_choice_follows_the_locale_and_a_fixed_one_ignores_it() {
        assert_eq!(Choice::System.resolve(Some("es-AR")), Language::Spanish);
        assert_eq!(Choice::System.resolve(Some("en-US")), Language::English);
        assert_eq!(Choice::System.resolve(None), Language::English);
        let english = Choice::Fixed(Language::English);
        assert_eq!(english.resolve(Some("es-AR")), Language::English);
        let spanish = Choice::Fixed(Language::Spanish);
        assert_eq!(spanish.resolve(Some("en-US")), Language::Spanish);
    }

    #[test]
    fn agent_locale_contents_publish_the_resolved_id_not_the_setting() {
        assert_eq!(
            agent_locale_contents(Choice::System.resolve(Some("es-AR"))),
            "es"
        );
        assert_eq!(agent_locale_contents(Choice::System.resolve(None)), "en");
        assert_eq!(
            agent_locale_contents(Choice::Fixed(Language::English).resolve(Some("es"))),
            "en"
        );
    }

    #[test]
    fn a_saved_choice_round_trips() {
        for choice in Choice::ALL {
            assert_eq!(Choice::from_id(Some(choice.id())), choice);
        }
    }

    #[test]
    fn without_a_saved_choice_the_interface_is_in_spanish() {
        let spanish = Choice::Fixed(Language::Spanish);
        assert_eq!(Choice::default(), spanish);
        assert_eq!(Choice::from_id(None), spanish);
        assert_eq!(Choice::from_id(Some("fr")), spanish);
        assert_eq!(Choice::from_id(Some("")), spanish);
        assert_eq!(
            Choice::from_id(None).resolve(Some("en-US")),
            Language::Spanish
        );
    }

    #[test]
    fn osdy_pal_keeps_its_name_and_localizes_companion_copy() {
        for (english, spanish) in [
            ("Osdy Pal", "Osdy Pal"),
            ("Import companion…", "Importar compañero de trabajo…"),
            ("Export companion…", "Exportar compañero de trabajo…"),
            (
                "No companions found yet.",
                "Todavía no hay compañeros de trabajo.",
            ),
            (
                "Enter a companion description.",
                "Escribe una descripción del compañero de trabajo.",
            ),
        ] {
            assert_eq!(tr(Language::English, english), english);
            assert_eq!(tr(Language::Spanish, english), spanish);
        }
    }

    #[test]
    fn spanish_translates_known_text_and_keeps_unknown_text_in_english() {
        assert_eq!(tr(Language::Spanish, "Language"), "Idioma");
        assert_eq!(tr(Language::English, "Language"), "Language");
        assert_eq!(tr(Language::Spanish, "No such text"), "No such text");
    }
}
