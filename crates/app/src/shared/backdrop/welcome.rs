//! The pre-release pose on Welcome of the embedded scenes that open with the
//! raccoon holding its rose: Mapache Voyager and Mapache Neon Tokyo.

use std::sync::{Arc, LazyLock};

use crate::shared::themes::{Source, Theme, example_themes};

const SHIPPED: [&str; 2] = ["Mapache Voyager", "Mapache Neon Tokyo"];

/// Each shipped scene's own code, and the one that waits before the release.
/// The engine loads the wrapper in the same JS block as the scene, so `first`
/// and `RELEASE` are its timeline origin and its rose-drop cue.
static SCENES: LazyLock<Vec<(Arc<str>, Arc<str>)>> = LazyLock::new(|| {
    let themes = example_themes();
    (SHIPPED.iter())
        .map(|name| {
            let scene = (themes.iter().find(|theme| theme.name == *name))
                .and_then(|theme| theme.background.as_ref()?.scene.as_ref())
                .expect("embedded raccoon theme with a scene");
            let held = format!("{}{START_BEFORE_RELEASE}", scene.code);
            (scene.code.clone(), held.into())
        })
        .collect()
});

const START_BEFORE_RELEASE: &str = r#"
for (const scene of Object.values(SCENES)) {
  const draw = scene.draw;
  scene.draw = function(g, t) {
    if (first === null) first = t - (RELEASE - 0.125);
    return draw.call(this, g, t);
  };
}
"#;

/// Override only a built-in catalog entry with its original scene code.
pub(super) fn rose_scene(theme: &Theme) -> Option<Arc<str>> {
    // Shipped examples and imports are both Source::App; imports have a file.
    if theme.source != Source::App || theme.file.is_some() {
        return None;
    }
    let shipped = SHIPPED.iter().position(|name| theme.name == *name)?;
    let scene = theme.background.as_ref()?.scene.as_ref()?;
    let (code, held) = &SCENES[shipped];
    (scene.code == *code).then(|| held.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::backdrop::scene::Engine;

    fn shipped(name: &str) -> Theme {
        example_themes()
            .into_iter()
            .find(|theme| theme.name == name)
            .unwrap()
    }

    fn code(theme: &Theme) -> Arc<str> {
        let background = theme.background.as_ref().unwrap();
        background.scene.as_ref().unwrap().code.clone()
    }

    #[test]
    fn welcome_rose_only_overrides_the_exact_scene_with_stable_source() {
        for name in SHIPPED {
            let mut altered = shipped(name);
            let scene = altered.background.as_mut().unwrap().scene.as_mut().unwrap();
            scene.code = format!("{}\n// custom scene", scene.code).into();
            assert!(rose_scene(&altered).is_none(), "{name}");
            let first = rose_scene(&shipped(name)).unwrap();
            let second = rose_scene(&shipped(name)).unwrap();
            assert!(Arc::ptr_eq(&first, &second), "{name}");
        }
    }

    #[test]
    fn welcome_rose_ignores_copies_of_the_shipped_theme() {
        for name in SHIPPED {
            let mut copied = shipped(name);
            copied.file = Some("copy.json".into());
            assert!(rose_scene(&copied).is_none(), "{name}: imported file");
            let mut renamed = shipped(name);
            renamed.name.push_str(" Copy");
            assert!(rose_scene(&renamed).is_none(), "{name}: renamed entry");
        }
        assert!(rose_scene(&shipped("Star Voyage")).is_none());
    }

    #[test]
    fn welcome_rose_holds_before_release_and_resumes_past_it() {
        for name in SHIPPED {
            let theme = shipped(name);
            let original = Engine::new(&code(&theme), "{}", 22.).unwrap();
            let welcome = Engine::new(&rose_scene(&theme).unwrap(), "{}", 22.).unwrap();
            let frame = |engine: &Engine, time| {
                let (commands, points) = engine.frame((800., 600.), time, None).unwrap();
                // Path terminators are NaNs; compare their encoded bits, too.
                let bits =
                    |values: Vec<f64>| values.into_iter().map(f64::to_bits).collect::<Vec<_>>();
                (bits(commands), bits(points))
            };
            frame(&original, 0.);

            let held = frame(&welcome, 20.);
            let resumed = frame(&welcome, 20.25);
            assert!(
                held == frame(&original, 9.125),
                "{name}: expected the pre-release pose"
            );
            assert!(
                resumed == frame(&original, 9.375),
                "{name}: expected the pose after release"
            );
            assert!(held != resumed, "{name}: resuming should advance the scene");
        }
    }
}
