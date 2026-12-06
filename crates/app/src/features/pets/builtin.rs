//! The supplied Codex packages, included byte-for-byte in the executable.

use std::sync::LazyLock;

use gentle_core::pets::{self, EmbeddedPet, PetPackage};

macro_rules! embedded {
    ($id:literal) => {
        (
            $id,
            &EmbeddedPet {
                manifest: include_str!(concat!("../../../assets/pets/", $id, "/pet.json")),
                sprite_path: "spritesheet.webp",
                spritesheet: include_bytes!(concat!(
                    "../../../assets/pets/",
                    $id,
                    "/spritesheet.webp"
                )),
            },
        )
    };
}

const FILES: [(&str, &EmbeddedPet); 4] = [
    embedded!("osdy-bit"),
    embedded!("pi"),
    embedded!("duodong"),
    embedded!("chaty-del-cafe"),
];

static PACKAGES: LazyLock<Vec<PetPackage>> = LazyLock::new(|| {
    FILES
        .into_iter()
        .filter_map(|(id, files)| match pets::load_builtin(id, files) {
            Ok(package) => Some(package),
            Err(error) => {
                eprintln!("gentle-shell-gpui: invalid included companion {id}: {error}");
                None
            }
        })
        .collect()
});

pub(super) fn packages() -> &'static [PetPackage] {
    &PACKAGES
}
