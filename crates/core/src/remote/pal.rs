//! The desktop's Pal on the phone (docs/remote-protocol.md, Pal): what the
//! `pal` event carries and how `pal_sprite` cuts the spritesheet. Finding the
//! Pal on screen, reading its sheet and hashing it are the app's.

use std::ops::Range;

use serde::Serialize;

use crate::pets::{PetManifest, PetState, SpriteVersion};

/// Most spritesheet bytes one `pal_sprite` response carries: its base64
/// stays well under the 1 MiB frame.
pub const CHUNK_SIZE: usize = 512 * 1024;

/// Largest spritesheet offered to the phone; a larger one is no Pal there.
pub const MAX_SPRITE_BYTES: u64 = 16 * 1024 * 1024;

/// The Pal the desktop shows, as the `pal` event sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pal {
    pub id: String,
    pub name: String,
    pub version: u32,
    /// The SHA-256 of the spritesheet, lowercase hex.
    pub sprite: String,
    pub pose: &'static str,
    pub row: u32,
    pub frames: &'static [u64],
}

impl Pal {
    pub fn new(manifest: &PetManifest, sprite: String, pose: PetState) -> Self {
        Self {
            id: manifest.id.clone(),
            name: manifest.display_name.clone(),
            version: sprite_version(manifest.version),
            sprite,
            pose: match pose {
                PetState::Idle => "idle",
                PetState::Running => "running",
                PetState::Waiting => "waiting",
                PetState::Review => "review",
                PetState::Jumping => "jumping",
                PetState::Failed => "failed",
                // Drags are the desktop pointer's; never an agent pose.
                PetState::RunningRight => "running-right",
                PetState::RunningLeft => "running-left",
            },
            row: pose.row(),
            frames: pose.durations(),
        }
    }
}

fn sprite_version(version: SpriteVersion) -> u32 {
    match version {
        SpriteVersion::V1 => 1,
        SpriteVersion::V2 => 2,
    }
}

#[derive(Debug, Serialize)]
pub struct Preview {
    sprite: String,
    version: u32,
}

impl Preview {
    pub fn new(sprite: String, version: SpriteVersion) -> Self {
        Self {
            sprite,
            version: sprite_version(version),
        }
    }
}

/// Whether a library id can be listed or selected without shortening it.
pub fn catalog_id(id: &str) -> bool {
    super::activity::valid_id(id)
}

#[derive(Debug, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub preview: Option<Preview>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub pals: Vec<Choice>,
    pub selected_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// `pal_sprite`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chunk {
    /// Base64.
    pub data: String,
    pub offset: u64,
    pub total: u64,
    pub mime: &'static str,
}

/// The bytes of a `total`-byte sheet that a `pal_sprite` at `offset`
/// returns; `None` when `offset` is at or past the end.
pub fn chunk_range(total: usize, offset: u64) -> Option<Range<usize>> {
    let start = usize::try_from(offset)
        .ok()
        .filter(|&start| start < total)?;
    Some(start..total.min(start + CHUNK_SIZE))
}

/// The sheet's image type, detected from its bytes.
pub fn mime(bytes: &[u8]) -> &'static str {
    image::guess_format(bytes).map_or("application/octet-stream", |format| format.to_mime_type())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::parse_manifest;
    use crate::remote::protocol::Event;
    use serde_json::json;

    fn manifest(version: u32, name: Option<&str>) -> PetManifest {
        let mut raw = json!({"id": "osdy-bit", "spriteVersionNumber": version,
            "spritesheetPath": "spritesheet.webp"});
        if let Some(name) = name {
            raw["displayName"] = name.into();
        }
        parse_manifest(&raw.to_string()).unwrap()
    }

    #[test]
    fn the_pal_event_names_the_pal_its_sheet_and_the_pose_to_loop() {
        let pal = Pal::new(
            &manifest(2, Some("Osdy Bit")),
            "ab12".into(),
            PetState::Running,
        );
        let frame: serde_json::Value =
            serde_json::from_str(&Event::Pal { pal: Some(pal) }.frame()).unwrap();
        assert_eq!(
            frame,
            json!({"event":"pal","data":{"pal":{"id":"osdy-bit","name":"Osdy Bit","version":2,
                "sprite":"ab12","pose":"running","row":7,"frames":[120,120,120,120,120,220]}}})
        );
        let v1 = Pal::new(&manifest(1, None), "cd".into(), PetState::Waiting);
        assert_eq!(
            (v1.name.as_str(), v1.version, v1.pose, v1.row, v1.frames),
            ("osdy-bit", 1, "waiting", 6, PetState::Waiting.durations())
        );
    }

    #[test]
    fn every_pose_the_desktop_plays_has_its_name_and_row() {
        for (state, pose, row) in [
            (PetState::Idle, "idle", 0),
            (PetState::Jumping, "jumping", 4),
            (PetState::Failed, "failed", 5),
            (PetState::Waiting, "waiting", 6),
            (PetState::Running, "running", 7),
            (PetState::Review, "review", 8),
        ] {
            let pal = Pal::new(&manifest(2, None), String::new(), state);
            assert_eq!(
                (pal.pose, pal.row, pal.frames),
                (pose, row, state.durations())
            );
        }
    }

    #[test]
    fn no_pal_is_null() {
        assert_eq!(
            Event::Pal { pal: None }.frame(),
            r#"{"event":"pal","data":{"pal":null}}"#
        );
    }

    #[test]
    fn chunks_cover_the_sheet_up_to_its_total_and_stop_there() {
        let total = 2 * CHUNK_SIZE + 10;
        assert_eq!(chunk_range(total, 0), Some(0..CHUNK_SIZE));
        assert_eq!(
            chunk_range(total, CHUNK_SIZE as u64),
            Some(CHUNK_SIZE..2 * CHUNK_SIZE)
        );
        assert_eq!(
            chunk_range(total, 2 * CHUNK_SIZE as u64),
            Some(2 * CHUNK_SIZE..total)
        );
        // Any offset below the end, aligned or not.
        assert_eq!(chunk_range(total, 7), Some(7..CHUNK_SIZE + 7));
        assert_eq!(chunk_range(total, total as u64 - 1), Some(total - 1..total));
        assert_eq!(chunk_range(total, total as u64), None);
        assert_eq!(chunk_range(total, u64::MAX), None);
        assert_eq!(chunk_range(0, 0), None);
    }

    #[test]
    fn the_mime_type_comes_from_the_bytes() {
        assert_eq!(mime(b"RIFF\x10\0\0\0WEBPVP8L"), "image/webp");
        assert_eq!(mime(b"\x89PNG\r\n\x1a\n\0\0"), "image/png");
        assert_eq!(mime(b"not an image"), "application/octet-stream");
    }
}
