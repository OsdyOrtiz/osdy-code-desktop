use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CastMember, Characters, Role};
use crate::office::{Face, Hair, Look, Rgb, Theme, Top};

pub(super) const PALETTES: [(Theme, Rgb); 8] = [
    (Theme::Night, rgb(0x58c8d0)),
    (Theme::Day, rgb(0xb83c5c)),
    (Theme::Forest, rgb(0x3c7c60)),
    (Theme::Sea, rgb(0x3a8aa8)),
    (Theme::Cherry, rgb(0xa84868)),
    (Theme::Night, rgb(0xd08830)),
    (Theme::Day, rgb(0x6858a8)),
    (Theme::Sea, rgb(0x3c8c6c)),
];

const fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The creator's skin, hair and clothes colours.
pub const SKIN: [Rgb; 6] = [
    rgb(0xffe0c2),
    rgb(0xf6c79b),
    rgb(0xe0a070),
    rgb(0xb8764a),
    rgb(0x8a5234),
    rgb(0x5c3524),
];
pub const HAIR: [Rgb; 8] = [
    rgb(0x2b2230),
    rgb(0x5a3524),
    rgb(0x9a5a2c),
    rgb(0xe0a840),
    rgb(0xc8482c),
    rgb(0xb8b4c8),
    rgb(0xe06aa0),
    rgb(0x4a8ad8),
];
pub const CLOTH: [Rgb; 8] = [
    rgb(0xe2543f),
    rgb(0xf0a030),
    rgb(0x58a860),
    rgb(0x3a9ab0),
    rgb(0x4a68d0),
    rgb(0x8a58c8),
    rgb(0xe0e0ec),
    rgb(0x3a3a52),
];

/// The longest name a character can have, in characters.
pub const MAX_NAME: usize = 24;
const VERSION: u32 = 1;

/// The characters file: only who was changed, over the defaults.
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    bosses: BTreeMap<usize, SavedCharacter>,
    roles: BTreeMap<Role, SavedCharacter>,
}

#[derive(Serialize, Deserialize)]
struct SavedCharacter {
    name: String,
    look: Look,
}

/// Whether `name` can be saved: not empty, trimmed, one line and not too long.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME
        && !name.chars().any(char::is_control)
}

fn parse(text: &str) -> Result<Saved, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if value.get("version").and_then(Value::as_u64) != Some(VERSION.into()) {
        return Err("unknown version".into());
    }
    let saved = Saved::deserialize(&value).map_err(|e| e.to_string())?;
    // Saving rewrites the whole file: refuse one with anything it would drop.
    if serde_json::to_value(&saved).map_err(|e| e.to_string())? != value {
        return Err("unknown fields".into());
    }
    Ok(saved)
}

impl Characters {
    /// Everyone the creator can change: the bosses, then the roles.
    pub fn members(&self) -> impl Iterator<Item = CastMember> + use<> {
        (0..self.bosses.len())
            .map(CastMember::Boss)
            .chain(Role::ALL.map(CastMember::Role))
    }

    pub fn contains(&self, member: CastMember) -> bool {
        match member {
            CastMember::Boss(i) => i < self.bosses.len(),
            CastMember::Role(_) => true,
        }
    }

    pub fn look(&self, member: CastMember) -> &Look {
        match member {
            CastMember::Boss(i) => &self.bosses[i],
            CastMember::Role(role) => &self.roles[role as usize],
        }
    }

    pub fn look_mut(&mut self, member: CastMember) -> &mut Look {
        match member {
            CastMember::Boss(i) => &mut self.bosses[i],
            CastMember::Role(role) => &mut self.roles[role as usize],
        }
    }

    pub fn name(&self, member: CastMember) -> &str {
        match member {
            CastMember::Boss(i) => &self.boss_names[i],
            CastMember::Role(role) => &self.role_names[role as usize],
        }
    }

    pub fn name_mut(&mut self, member: CastMember) -> &mut String {
        match member {
            CastMember::Boss(i) => &mut self.boss_names[i],
            CastMember::Role(role) => &mut self.role_names[role as usize],
        }
    }

    /// The defaults with the characters file's changes. An error when any of
    /// it isn't understood.
    pub fn from_saved(text: &str) -> Result<Self, String> {
        Self::default().with(parse(text)?)
    }

    /// The file's next text and the characters it gives: `saved` as it is now
    /// plus only what `edited` changed since `base`, so another window's
    /// changes to other characters stay. An error when `saved` isn't
    /// understood or a change isn't valid.
    pub fn merge_saved(
        saved: Option<&str>,
        base: &Self,
        edited: &Self,
    ) -> Result<(String, Self), String> {
        let mut saved = match saved {
            Some(text) => {
                // Also what this save would replace must be valid.
                Self::from_saved(text)?;
                parse(text)?
            }
            None => Saved {
                version: VERSION,
                bosses: BTreeMap::new(),
                roles: BTreeMap::new(),
            },
        };
        for member in edited.members() {
            let character = SavedCharacter {
                name: edited.name(member).to_owned(),
                look: *edited.look(member),
            };
            if base.name(member) == character.name && *base.look(member) == character.look {
                continue;
            }
            match member {
                CastMember::Boss(i) => saved.bosses.insert(i, character),
                CastMember::Role(role) => saved.roles.insert(role, character),
            };
        }
        let text = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?;
        Ok((text + "\n", Self::default().with(saved)?))
    }

    fn with(mut self, saved: Saved) -> Result<Self, String> {
        let bosses = saved
            .bosses
            .into_iter()
            .map(|(i, c)| (CastMember::Boss(i), c));
        let roles = saved
            .roles
            .into_iter()
            .map(|(r, c)| (CastMember::Role(r), c));
        for (member, character) in bosses.chain(roles) {
            if !self.contains(member) {
                return Err("unknown boss".into());
            }
            if !valid_name(&character.name) {
                return Err("invalid name".into());
            }
            *self.name_mut(member) = character.name;
            *self.look_mut(member) = character.look;
        }
        Ok(self)
    }
}

impl Default for Characters {
    fn default() -> Self {
        let osdy = Look {
            woman: false,
            skin: SKIN[1],
            hair: Hair::Short,
            hair_color: HAIR[0],
            face: Face::Beard,
            top: Top::Suit,
            top_color: rgb(0x3c4c8c),
            legs_color: rgb(0x2c3460),
            detail_color: rgb(0xe8a030),
            glasses: false,
            headphones: false,
            cap: false,
        };
        let lisha = Look {
            woman: true,
            skin: SKIN[2],
            hair: Hair::Long,
            hair_color: HAIR[1],
            face: Face::Smile,
            top_color: rgb(0xb83c5c),
            legs_color: rgb(0x5c2440),
            detail_color: rgb(0xf0d070),
            ..osdy
        };
        let bruno = Look {
            skin: SKIN[4],
            hair: Hair::Shaved,
            face: Face::Smile,
            top_color: rgb(0x3c7c60),
            legs_color: rgb(0x28483c),
            detail_color: rgb(0xf4f0ea),
            glasses: true,
            ..osdy
        };
        let explore = Look {
            woman: true,
            skin: SKIN[3],
            hair: Hair::Curly,
            face: Face::Smile,
            top: Top::Hoodie,
            top_color: rgb(0x4aa06c),
            legs_color: rgb(0x6c5440),
            detail_color: rgb(0x4aa06c),
            ..osdy
        };
        let worker = Look {
            hair: Hair::Spiky,
            hair_color: HAIR[3],
            face: Face::Calm,
            top: Top::Overalls,
            top_color: rgb(0xf0a030),
            legs_color: rgb(0x3c68b0),
            detail_color: rgb(0xf0a030),
            headphones: true,
            ..osdy
        };
        let verify = Look {
            woman: true,
            skin: SKIN[0],
            hair: Hair::Bun,
            hair_color: HAIR[4],
            face: Face::Serious,
            top: Top::LabCoat,
            top_color: rgb(0xf0f0f8),
            legs_color: rgb(0x50507c),
            detail_color: rgb(0x58a8b8),
            glasses: true,
            ..osdy
        };
        let reviewer = Look {
            woman: true,
            skin: SKIN[4],
            hair: Hair::Bob,
            hair_color: HAIR[5],
            face: Face::Serious,
            top: Top::Shirt,
            top_color: rgb(0x8a70d0),
            legs_color: rgb(0x443458),
            detail_color: rgb(0xe8b050),
            glasses: true,
            ..osdy
        };
        let other = Look {
            skin: SKIN[2],
            hair_color: HAIR[2],
            face: Face::Freckles,
            top: Top::TShirt,
            top_color: rgb(0x58a8b8),
            legs_color: rgb(0x38586c),
            detail_color: rgb(0x58a8b8),
            cap: true,
            ..osdy
        };
        Self {
            bosses: vec![
                osdy,
                lisha,
                bruno,
                Look {
                    hair: Hair::Bob,
                    hair_color: HAIR[0],
                    skin: SKIN[0],
                    top_color: rgb(0x3a8aa8),
                    legs_color: rgb(0x284c68),
                    glasses: true,
                    ..lisha
                },
                Look {
                    hair: Hair::Spiky,
                    hair_color: HAIR[4],
                    face: Face::Freckles,
                    skin: SKIN[0],
                    top_color: rgb(0xa84868),
                    legs_color: rgb(0x5c2c44),
                    ..osdy
                },
                Look {
                    hair: Hair::Curly,
                    skin: SKIN[4],
                    top_color: rgb(0xd08830),
                    legs_color: rgb(0x6c4424),
                    ..lisha
                },
                Look {
                    hair: Hair::Short,
                    hair_color: HAIR[5],
                    skin: SKIN[1],
                    top_color: rgb(0x6858a8),
                    legs_color: rgb(0x3c3464),
                    ..bruno
                },
                Look {
                    hair: Hair::Ponytail,
                    hair_color: HAIR[3],
                    skin: SKIN[1],
                    top_color: rgb(0x3c8c6c),
                    legs_color: rgb(0x285444),
                    ..lisha
                },
            ],
            boss_names: [
                "Osdy", "Lisha", "Bruno", "Carla", "Nico", "Irene", "Teo", "Mara",
            ]
            .map(String::from)
            .to_vec(),
            roles: [explore, worker, verify, reviewer, other],
            role_names: ["Malena", "Tomi", "Vera", "Rosa", "Leo"].map(String::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const WORKER: CastMember = CastMember::Role(Role::Worker);

    fn named(member: CastMember, name: &str) -> Characters {
        let mut cast = Characters::default();
        *cast.name_mut(member) = name.into();
        cast
    }

    #[test]
    fn office_saved_characters_round_trip_every_part_of_a_look() {
        let base = Characters::default();
        let mut edited = named(CastMember::Boss(7), "Ñandú");
        let look = Look {
            woman: true,
            skin: SKIN[5],
            hair: Hair::Ponytail,
            hair_color: HAIR[7],
            face: Face::Freckles,
            top: Top::Dress,
            top_color: CLOTH[0],
            legs_color: CLOTH[1],
            detail_color: CLOTH[2],
            glasses: true,
            headphones: true,
            cap: true,
        };
        *edited.look_mut(CastMember::Boss(7)) = look;
        edited.look_mut(WORKER).cap = true;
        let (text, saved) = Characters::merge_saved(None, &base, &edited).unwrap();
        assert_eq!(saved, edited);
        assert_eq!(Characters::from_saved(&text), Ok(edited));
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["bosses"].as_object().unwrap().len(), 1);
        assert_eq!(value["bosses"]["7"]["look"]["top"], "dress");
        assert_eq!(value["roles"]["worker"]["name"], "Tomi");
    }

    #[test]
    fn office_saving_keeps_what_another_window_changed_in_the_meantime() {
        let base = Characters::default();
        let other = named(WORKER, "Ana");
        let (disk, _) = Characters::merge_saved(None, &base, &other).unwrap();
        let mine = named(CastMember::Boss(0), "Beto");
        let (text, saved) = Characters::merge_saved(Some(&disk), &base, &mine).unwrap();
        assert_eq!(saved.name(WORKER), "Ana");
        assert_eq!(saved.name(CastMember::Boss(0)), "Beto");
        assert_eq!(Characters::from_saved(&text), Ok(saved));
    }

    #[test]
    fn office_refuses_a_file_it_does_not_fully_understand() {
        let base = Characters::default();
        let edited = named(WORKER, "Ana");
        let (text, _) = Characters::merge_saved(None, &base, &edited).unwrap();
        let good: Value = serde_json::from_str(&text).unwrap();
        let mut files = vec!["".to_owned(), "{".into(), "[]".into(), "{}".into()];
        let mut change = |path: &str, value: Value| {
            let mut file = good.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            file.pointer_mut(parent).unwrap()[key] = value;
            files.push(file.to_string());
        };
        change("/version", json!(2));
        change("/theme", json!("night"));
        change("/bosses/8", good["roles"]["worker"].clone());
        change("/bosses/07", good["roles"]["worker"].clone());
        change("/roles/pilot", good["roles"]["worker"].clone());
        change("/roles/worker/name", json!(""));
        change("/roles/worker/look/hat", json!(true));
        change("/roles/worker/look/hair", json!("mohawk"));
        change("/roles/worker/look/skin", json!([256, 0, 0]));
        for file in files {
            assert!(Characters::from_saved(&file).is_err(), "{file}");
            assert!(
                Characters::merge_saved(Some(&file), &base, &edited).is_err(),
                "{file}"
            );
        }
    }

    #[test]
    fn office_names_are_one_short_trimmed_line() {
        let longest = "ñ".repeat(MAX_NAME);
        for name in ["Ana", "José Luis", &longest] {
            assert!(valid_name(name), "{name}");
        }
        let too_long = "ñ".repeat(MAX_NAME + 1);
        for name in ["", " ", " Ana", "Ana\nLuz", &too_long] {
            assert!(!valid_name(name), "{name}");
            let edited = named(WORKER, name);
            assert!(
                Characters::merge_saved(None, &Characters::default(), &edited).is_err(),
                "{name}"
            );
        }
    }
}
