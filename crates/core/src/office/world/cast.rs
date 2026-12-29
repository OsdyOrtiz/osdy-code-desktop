use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CastMember, Characters, Role};
use crate::office::{Face, Frames, Hair, Look, Rgb, Theme, Top};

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
    /// The bosses new offices are given, in order.
    pub const BOSSES: [CastMember; 5] = [
        CastMember::Boss(0),
        CastMember::Boss(4),
        CastMember::Boss(2),
        CastMember::Boss(1),
        CastMember::Boss(5),
    ];

    /// Everyone the creator can change and choose: the bosses and teammates
    /// new offices are given, then the others.
    pub fn members(&self) -> impl Iterator<Item = CastMember> + use<> {
        let others = (0..self.bosses.len())
            .map(CastMember::Boss)
            .filter(|member| !Self::BOSSES.contains(member));
        Self::BOSSES
            .into_iter()
            .chain(Role::ALL.map(CastMember::Role))
            .chain(others)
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
            skin: rgb(0xeeae78),
            hair: Hair::Fade,
            hair_color: rgb(0x2c2224),
            face: Face::Grin,
            top: Top::Pullover,
            top_color: rgb(0x2e2a2c),
            legs_color: rgb(0x4c4042),
            detail_color: rgb(0xf4f0ea),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Gold,
        };
        let lisha = Look {
            woman: true,
            skin: rgb(0xffd4b4),
            hair: Hair::Headband,
            hair_color: rgb(0xc4482c),
            face: Face::Smile,
            top: Top::SkirtSuit,
            top_color: rgb(0x8ca8e8),
            legs_color: rgb(0xe4e8f8),
            detail_color: rgb(0xf4f0ea),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Clear,
        };
        let mario = Look {
            woman: false,
            skin: rgb(0xf2b67e),
            hair: Hair::Crew,
            hair_color: rgb(0x26222a),
            face: Face::Stubble,
            top: Top::DressShirt,
            top_color: rgb(0x8c3430),
            legs_color: rgb(0x9c94a4),
            detail_color: rgb(0x2c2a34),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Clear,
        };
        let ada = Look {
            woman: true,
            skin: rgb(0xfcc8a4),
            hair: Hair::Long,
            hair_color: rgb(0x2a2028),
            face: Face::Smile,
            top: Top::Blazer,
            top_color: rgb(0x34303a),
            legs_color: rgb(0xecccc0),
            detail_color: rgb(0xf4f0ea),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Clear,
        };
        let romario = Look {
            woman: false,
            skin: rgb(0xf8c49c),
            hair: Hair::Quiff,
            hair_color: rgb(0x201e28),
            face: Face::Smirk,
            top: Top::PinstripeShirt,
            top_color: rgb(0xc4d4f4),
            legs_color: rgb(0x2c3060),
            detail_color: rgb(0x2c3468),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        };
        let nohelia = Look {
            woman: true,
            skin: rgb(0xf6c094),
            hair: Hair::Waves,
            hair_color: rgb(0x6c4028),
            face: Face::Smile,
            top: Top::Blazer,
            top_color: rgb(0x443230),
            legs_color: rgb(0x8c7c74),
            detail_color: rgb(0xf4ecdc),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Clear,
        };
        let juan = Look {
            woman: false,
            skin: rgb(0xeeae78),
            hair: Hair::ShortWaves,
            hair_color: rgb(0x302828),
            face: Face::Smile,
            top: Top::DressShirt,
            top_color: rgb(0xf0f0f4),
            legs_color: rgb(0x445064),
            detail_color: rgb(0x2c2a34),
            glasses: false,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        };
        let jeanine = Look {
            woman: true,
            skin: rgb(0xf8c49c),
            hair: Hair::CenterPart,
            hair_color: rgb(0x5c382c),
            face: Face::Smile,
            top: Top::Sleeveless,
            top_color: rgb(0x3c2c30),
            legs_color: rgb(0x4c3838),
            detail_color: rgb(0xb8703c),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Gold,
        };
        let edgardo = Look {
            woman: false,
            skin: rgb(0xeeae78),
            hair: Hair::Crew,
            hair_color: rgb(0x3c302e),
            face: Face::Smile,
            top: Top::HalfZip,
            top_color: rgb(0x2c3464),
            legs_color: rgb(0xc8a07c),
            detail_color: rgb(0xf4a8b8),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        };
        let maryury = Look {
            woman: true,
            skin: rgb(0xfac8a0),
            hair: Hair::LongCurls,
            hair_color: rgb(0xd89438),
            face: Face::Smile,
            top: Top::StrapDress,
            top_color: rgb(0x34343c),
            legs_color: rgb(0x34343c),
            detail_color: rgb(0x2c6854),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Red,
        };
        let udaldo = Look {
            woman: false,
            skin: rgb(0xeeae78),
            hair: Hair::SideSwept,
            hair_color: rgb(0x34303a),
            face: Face::Smile,
            top: Top::PocketShirt,
            top_color: rgb(0x489060),
            legs_color: rgb(0x50505c),
            detail_color: rgb(0x2c2a34),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        };
        let daniela = Look {
            woman: true,
            skin: rgb(0xf6bc8c),
            hair: Hair::SweptBob,
            hair_color: rgb(0x8c4c28),
            face: Face::Calm,
            top: Top::Blouse,
            top_color: rgb(0xf4ecdc),
            legs_color: rgb(0x40343a),
            detail_color: rgb(0xc83c50),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::CatEye,
        };
        let gabriel = Look {
            woman: false,
            skin: rgb(0xeeae78),
            hair: Hair::ShortWaves,
            hair_color: rgb(0x382c38),
            face: Face::Cool,
            top: Top::PinstripeShirt,
            top_color: rgb(0xf0dcc4),
            legs_color: rgb(0x4c4048),
            detail_color: rgb(0x98302c),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Gold,
        };
        let fabiola = Look {
            woman: true,
            skin: rgb(0xfac49a),
            hair: Hair::OverShoulder,
            hair_color: rgb(0x3c2c44),
            face: Face::Smile,
            top: Top::BeltedBlouse,
            top_color: rgb(0x8ca4dc),
            legs_color: rgb(0xf4e4c4),
            detail_color: rgb(0x5c3428),
            glasses: true,
            headphones: false,
            cap: false,
            frames: Frames::Clear,
        };
        Self {
            bosses: vec![
                osdy, lisha, mario, ada, romario, nohelia, juan, jeanine, edgardo,
            ],
            boss_names: [
                "Osdy", "Lisha", "Mario", "Ada", "Romario", "Nohelia", "Juan", "Jeanine", "Edgardo",
            ]
            .map(String::from)
            .to_vec(),
            // The teammates in every office: the most different ones.
            roles: [maryury, udaldo, daniela, gabriel, fabiola],
            role_names: ["Maryury", "Udaldo", "Daniela", "Gabriel", "Fabiola"].map(String::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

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
            frames: Frames::Red,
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
        assert_eq!(value["bosses"]["7"]["look"]["frames"], "red");
        assert_eq!(value["roles"]["worker"]["name"], "Udaldo");
    }

    #[test]
    fn office_has_fourteen_different_people_to_choose_from() {
        let cast = Characters::default();
        let names: Vec<_> = cast.members().map(|m| cast.name(m)).collect();
        assert_eq!(
            names,
            [
                "Osdy", "Romario", "Mario", "Lisha", "Nohelia", "Maryury", "Udaldo", "Daniela",
                "Gabriel", "Fabiola", "Ada", "Juan", "Jeanine", "Edgardo",
            ]
        );
        let looks: HashSet<_> = cast.members().map(|m| *cast.look(m)).collect();
        assert_eq!(looks.len(), 14);
    }

    /// Saved before the new hair, clothes and glasses, with eight bosses.
    #[test]
    fn office_keeps_the_characters_saved_by_an_earlier_version() {
        let old = json!({
            "version": 1,
            "bosses": {
                "2": {"name": "Bru", "look": {
                    "woman": false, "skin": [138, 82, 52], "hair": "shaved",
                    "hair_color": [43, 34, 48], "face": "smile", "top": "suit",
                    "top_color": [60, 124, 96], "legs_color": [40, 72, 60],
                    "detail_color": [244, 240, 234],
                    "glasses": true, "headphones": false, "cap": true
                }},
                "7": {"name": "Mara", "look": {
                    "woman": true, "skin": [246, 199, 155], "hair": "ponytail",
                    "hair_color": [224, 168, 64], "face": "smile", "top": "suit",
                    "top_color": [60, 140, 108], "legs_color": [40, 84, 68],
                    "detail_color": [240, 208, 112],
                    "glasses": false, "headphones": true, "cap": false
                }}
            },
            "roles": {"worker": {"name": "Ana", "look": {
                "woman": true, "skin": [255, 224, 194], "hair": "bun",
                "hair_color": [200, 72, 44], "face": "freckles", "top": "lab_coat",
                "top_color": [240, 240, 248], "legs_color": [80, 80, 124],
                "detail_color": [88, 168, 184],
                "glasses": true, "headphones": false, "cap": false
            }}}
        });
        let loaded = Characters::from_saved(&old.to_string()).unwrap();
        let mut expected = Characters::default();
        for (member, saved) in [
            (CastMember::Boss(2), &old["bosses"]["2"]),
            (CastMember::Boss(7), &old["bosses"]["7"]),
            (WORKER, &old["roles"]["worker"]),
        ] {
            *expected.name_mut(member) = saved["name"].as_str().unwrap().into();
            *expected.look_mut(member) = Look::deserialize(&saved["look"]).unwrap();
        }
        assert_eq!(loaded, expected);
        assert_eq!(loaded.look(CastMember::Boss(2)).frames, Frames::Dark);

        // Saving the new ninth boss leaves every earlier character as it was.
        let mut edited = loaded.clone();
        *edited.name_mut(CastMember::Boss(8)) = "Nueve".into();
        let (text, saved) =
            Characters::merge_saved(Some(&old.to_string()), &loaded, &edited).unwrap();
        assert_eq!(saved, edited);
        let mut value: Value = serde_json::from_str(&text).unwrap();
        value["bosses"]
            .as_object_mut()
            .unwrap()
            .remove("8")
            .unwrap();
        assert_eq!(value, old);
    }

    /// The file names everyone by the place they had before some bosses
    /// became teammates.
    #[test]
    fn office_keeps_every_saved_character_under_its_original_key() {
        let original = [
            ("/bosses/0", "Osdy"),
            ("/bosses/1", "Lisha"),
            ("/bosses/2", "Mario"),
            ("/bosses/3", "Ada"),
            ("/bosses/4", "Romario"),
            ("/bosses/5", "Nohelia"),
            ("/bosses/6", "Juan"),
            ("/bosses/7", "Jeanine"),
            ("/bosses/8", "Edgardo"),
            ("/roles/explorer", "Maryury"),
            ("/roles/worker", "Udaldo"),
            ("/roles/verifier", "Daniela"),
            ("/roles/reviewer", "Gabriel"),
            ("/roles/other", "Fabiola"),
        ];
        let base = Characters::default();
        let mut edited = base.clone();
        for member in base.members() {
            edited.name_mut(member).push_str(" 2");
            edited.look_mut(member).cap = true;
        }
        let (text, saved) = Characters::merge_saved(None, &base, &edited).unwrap();
        assert_eq!(saved, edited);
        assert_eq!(Characters::from_saved(&text), Ok(edited));
        let value: Value = serde_json::from_str(&text).unwrap();
        for (key, name) in original {
            let character = value.pointer(key).unwrap();
            assert_eq!(character["name"], format!("{name} 2"), "{key}");
            assert_eq!(character["look"]["cap"], true, "{key}");
        }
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
        change("/bosses/9", good["roles"]["worker"].clone());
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
