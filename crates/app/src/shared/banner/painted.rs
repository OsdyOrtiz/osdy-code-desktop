//! What a piece of the brand paints, without a screen to paint it on.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use ::gpui::HeadlessAppContext;
use gpui_kit::*;

use crate::shared::assets::AppAssets;
use crate::shared::themes::{self, Theme};

type Scenes = Rc<RefCell<Box<dyn Fn() -> AnyElement>>>;
type Colors = Rc<RefCell<Vec<Background>>>;

pub(super) struct Studio {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    scene: Scenes,
    colors: Colors,
}

impl Studio {
    pub fn new(still: bool) -> Self {
        let scene: Scenes = Rc::new(RefCell::new(Box::new(|| Empty.into_any_element())));
        let colors = Colors::default();
        let kept = colors.clone();
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(NoopTextSystem::new()),
            Arc::new(AppAssets),
            move || Ok(Some(Box::new(Recorder(kept.clone())))),
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(still);
        });
        let shown = scene.clone();
        let window = cx
            .open_window(size(px(1100.), px(700.)), |_, cx| cx.new(|_| Stage(shown)))
            .unwrap()
            .into();
        Self {
            cx,
            window,
            scene,
            colors,
        }
    }

    /// The color of every shape, glow and drawing of `scene` in `theme`.
    pub fn paint(
        &mut self,
        theme: &Theme,
        scene: impl Fn() -> AnyElement + 'static,
    ) -> Vec<Background> {
        *self.scene.borrow_mut() = Box::new(scene);
        themes::with_test_theme(theme, || {
            let window = self.window;
            self.cx
                .update_window(window, |view, window, cx| {
                    cx.notify(view.entity_id());
                    window.draw(cx).clear(cx);
                    let _ = window.render_to_image();
                })
                .unwrap();
        });
        self.colors.take()
    }
}

struct Stage(Scenes);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(self.0.borrow()())
    }
}

struct Recorder(Colors);

impl PlatformHeadlessRenderer for Recorder {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        _: Size<DevicePixels>,
    ) -> Result<image::RgbaImage> {
        let mut colors = self.0.borrow_mut();
        colors.extend(scene.shadows.iter().map(|one| Background::from(one.color)));
        colors.extend(scene.quads.iter().map(|one| one.background));
        colors.extend(
            scene
                .quads
                .iter()
                .map(|one| Background::from(one.border_color)),
        );
        colors.extend(scene.paths.iter().map(|one| one.color));
        colors.extend(
            scene
                .monochrome_sprites
                .iter()
                .map(|one| Background::from(one.color)),
        );
        Ok(image::RgbaImage::new(1, 1))
    }

    fn render_scene(&mut self, _: &Scene, _: Size<DevicePixels>) -> Result<()> {
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::new(Atlas)
    }
}

/// Keeps nothing of a drawing but its size.
struct Atlas;

impl PlatformAtlas for Atlas {
    fn get_or_insert_with<'a>(
        &self,
        _: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        Ok(build()?.map(|(size, _)| AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: AtlasTextureKind::Monochrome,
            },
            tile_id: TileId(0),
            padding: 0,
            bounds: Bounds::new(Point::default(), size),
        }))
    }

    fn remove(&self, _: &AtlasKey) {}
}
