//! Spanish text of Osdy Office's character creator.

pub(super) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "Characters" => "Personajes",
        "Bosses" => "Jefes",
        "Boss" => "Jefe",
        "Subagents" => "Subagentes",
        "Explorer" => "Explorador",
        "Verifier" => "Verificador",
        "Reviewer" => "Revisor",
        "Other subagents" => "Otros subagentes",
        "This session's boss" => "Jefe de esta sesión",
        "Use in this session" => "Usar en esta sesión",
        "{role}, in every session" => "{role}, en todas las sesiones",
        "Represents" => "Representa a",
        "Standing" => "Quieto",
        "Walking" => "Caminando",
        "Resting" => "Descansando",
        "From behind" => "De espalda",
        "Body" => "Cuerpo",
        "Woman" => "Mujer",
        "Man" => "Hombre",
        "Skin" => "Piel",
        "very light skin" => "piel muy clara",
        "light skin" => "piel clara",
        "medium skin" => "piel media",
        "tan skin" => "piel morena",
        "dark skin" => "piel oscura",
        "very dark skin" => "piel muy oscura",
        "Hairstyle" => "Peinado",
        "Short hair" => "Corto",
        "Spiky hair" => "En puntas",
        "Bob" => "Melena",
        "Long hair" => "Largo",
        "Ponytail" => "Coleta",
        "Bun" => "Rodete",
        "Curly hair" => "Rizado",
        "Shaved" => "Rapado",
        "Hair color" => "Color de pelo",
        "black hair" => "pelo negro",
        "brown hair" => "pelo castaño",
        "copper hair" => "pelo cobrizo",
        "blond hair" => "pelo rubio",
        "red hair" => "pelo pelirrojo",
        "gray hair" => "pelo gris",
        "pink hair" => "pelo rosa",
        "blue hair" => "pelo azul",
        "Face" => "Cara",
        "Relaxed" => "Tranquila",
        "Smile" => "Sonrisa",
        "Serious" => "Seria",
        "Freckles" => "Pecas",
        "Beard" => "Barba",
        "Clothes" => "Ropa",
        "T-shirt" => "Remera",
        "Shirt" => "Camisa",
        "Hoodie" => "Buzo",
        "Suit" => "Saco",
        "Lab coat" => "Bata",
        "Overalls" => "Overol",
        "Dress" => "Vestido",
        "Clothes color" => "Color de ropa",
        "Pants color" => "Color de pantalón",
        "Tie or shirt color" => "Color de corbata o camisa",
        "red" => "rojo",
        "orange" => "naranja",
        "green" => "verde",
        "turquoise" => "turquesa",
        "blue" => "azul",
        "purple" => "violeta",
        "white" => "blanco",
        "dark gray" => "gris oscuro",
        "Accessories" => "Accesorios",
        "Glasses" => "Anteojos",
        "Headphones" => "Auriculares",
        "Cap" => "Gorra",
        "Surprise me" => "Al azar",
        "Save characters" => "Guardar personajes",
        "Write a name of up to {max} characters." => "Escribe un nombre de hasta {max} caracteres.",
        "The characters weren't saved: {error}" => "No se guardaron los personajes: {error}",
        "The saved characters can't be read, so these are the original ones. The file won't be changed: {error}" => {
            "No se pueden leer los personajes guardados, así que estos son los originales. El archivo no se modificará: {error}"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::i18n::{Language, tr};

    /// An earlier table with the same English text would win.
    #[test]
    fn office_creator_words_keep_their_meaning_in_the_creator() {
        for (english, spanish) in [
            ("Explorer", "Explorador"),
            ("Subagents", "Subagentes"),
            ("Standing", "Quieto"),
            ("Relaxed", "Tranquila"),
            ("Suit", "Saco"),
            ("Cap", "Gorra"),
            ("green", "verde"),
            ("Name", "Nombre"),
            ("It needs you", "Te necesita"),
            ("Cancel", "Cancelar"),
        ] {
            assert_eq!(tr(Language::Spanish, english), spanish);
        }
    }
}
