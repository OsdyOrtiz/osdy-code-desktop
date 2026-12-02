//! Export: the selected shapes (all of them when nothing is selected) saved
//! as a PNG or SVG file where the user picks, with images embedded. The
//! picture itself comes from `gentle_core::canvas::export`; the window
//! shows the outcome ([`CanvasEvent::Notice`]).

use base64::Engine as _;
use gentle_core::canvas::export::{self, PNG_SCALE, Picture};

use super::*;
use crate::shared::i18n::{Message, t};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Png,
    Svg,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Svg => "svg",
        }
    }
}

/// An image file as a data URI to embed; `None` when it can't be read.
fn embed(path: &str) -> Option<String> {
    let mime = export::image_mime(path)?;
    let bytes = std::fs::read(path).ok()?;
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// The file's bytes: the SVG, or a PNG drawn from it at [`PNG_SCALE`].
pub(super) fn encode(picture: &Picture, format: Format) -> Result<Vec<u8>, String> {
    match format {
        Format::Svg => Ok(picture.svg.clone().into_bytes()),
        Format::Png => crate::shared::backdrop::preview::rasterize_at(
            &picture.svg,
            (
                (picture.area.w * PNG_SCALE).ceil() as u32,
                (picture.area.h * PNG_SCALE).ceil() as u32,
            ),
            PNG_SCALE,
        )?
        .encode_png()
        .map_err(|e| e.to_string()),
    }
}

impl CanvasView {
    /// Asks where to save, then writes the export there and says so.
    pub(super) fn export(&mut self, format: Format, cx: &mut Context<Self>) {
        let doc = self.doc.clone();
        let selected = self.selected.clone();
        let has_content = doc
            .shapes
            .iter()
            .any(|s| selected.is_empty() || selected.contains(&s.id));
        if !has_content {
            cx.emit(CanvasEvent::Notice(Err(t(
                "Nothing to export: the canvas is empty",
            )
            .into())));
            return;
        }
        let light = paint::light();
        let name = export::file_name(&self.title(), format.extension());
        let picked = cx.prompt_for_new_path(&self.cwd, Some(&name));
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(error)) => {
                    let error = t("Couldn't ask where to save: {error}")
                        .replace("{error}", &error.to_string());
                    let _ = this.update(cx, |_, cx| cx.emit(CanvasEvent::Notice(Err(error))));
                    return;
                }
                // Cancelled.
                _ => return,
            };
            let notice = cx
                .background_executor()
                .spawn(async move {
                    let picture = export::picture(&doc, &selected, light, &embed)
                        .ok_or_else(|| t("Nothing to export: the canvas is empty").to_string())?;
                    let bytes = encode(&picture, format).map_err(|error| {
                        Message::with("Couldn't export: {error}", [("{error}", error)]).render()
                    })?;
                    std::fs::write(&path, bytes)
                        .map(|()| t("Saved {path}").replace("{path}", &path.display().to_string()))
                        .map_err(|e| {
                            Message::with(
                                "Couldn't save {path}: {error}",
                                [
                                    ("{path}", path.display().to_string()),
                                    ("{error}", e.to_string()),
                                ],
                            )
                            .render()
                        })
                })
                .await;
            let _ = this.update(cx, |_, cx| cx.emit(CanvasEvent::Notice(notice)));
        })
        .detach();
    }
}
