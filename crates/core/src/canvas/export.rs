//! Exporting a canvas as a picture: the selected shapes, or all of them
//! when nothing is selected, framed with a margin on the page color.

use super::geom::Rect;
use super::{Doc, Shape, agent, bounds_of};

/// Space around the exported shapes, page units.
pub const MARGIN: f32 = 24.;
/// How much bigger than the page a PNG export is drawn.
pub const PNG_SCALE: f32 = 2.;

/// An export: its SVG and the page area it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub svg: String,
    pub area: Rect,
}

/// The shapes `selected` names (all of them when it's empty) as an SVG,
/// `None` when there's nothing to export. `image` turns an image's path into
/// an `href` to embed (see [`agent::svg_of`]).
pub fn picture(
    doc: &Doc,
    selected: &[u64],
    light: bool,
    image: &dyn Fn(&str) -> Option<String>,
) -> Option<Picture> {
    let shapes: Vec<&Shape> = doc
        .shapes
        .iter()
        .filter(|s| selected.is_empty() || selected.contains(&s.id))
        .collect();
    let area = bounds_of(shapes.iter().copied())?.expand(MARGIN);
    Some(Picture {
        svg: agent::svg_of(shapes, &area, light, image),
        area,
    })
}

/// A file name for the export: the canvas's name with `extension`.
pub fn file_name(canvas: &str, extension: &str) -> String {
    let name: String = canvas
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let name = if name.is_empty() { "canvas" } else { &name };
    format!("{name}.{extension}")
}

/// The MIME type of an image file, by its extension, for a data URI.
pub fn image_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> Rect {
        Rect {
            x: 0.,
            y: 0.,
            w: 800.,
            h: 600.,
        }
    }

    fn add(doc: &mut Doc, op: serde_json::Value) {
        let r = agent::handle(doc, view(), true, &json!({"action": "edit", "ops": [op]}));
        assert_eq!(r.json["ok"], json!(true), "{}", r.json);
    }

    fn two_boxes() -> Doc {
        let mut doc = Doc::default();
        add(
            &mut doc,
            json!({"op": "add", "type": "rect", "x": 0, "y": 0, "w": 100, "h": 50}),
        );
        add(
            &mut doc,
            json!({"op": "add", "type": "text", "x": 60, "y": 10, "text": "second"}),
        );
        doc
    }

    #[test]
    fn nothing_to_export_on_an_empty_canvas() {
        assert_eq!(picture(&Doc::default(), &[], true, &|_| None), None);
    }

    #[test]
    fn without_a_selection_it_exports_every_shape_with_a_margin() {
        let doc = two_boxes();
        let p = picture(&doc, &[], true, &|_| None).expect("a picture");
        let all = doc.content_bounds().unwrap().expand(MARGIN);
        assert_eq!(p.area, all);
        assert!(p.svg.starts_with("<svg"));
        assert!(p.svg.contains("second"));
        assert!(p.svg.contains("fill=\"#ffffff\""), "light page");
    }

    #[test]
    fn with_a_selection_it_exports_only_the_selected_shapes() {
        let doc = two_boxes();
        let first = doc.shapes[0].id;
        let p = picture(&doc, &[first], true, &|_| None).expect("a picture");
        assert_eq!(p.area, doc.shapes[0].bounds().expand(MARGIN));
        // The text overlaps the rectangle but isn't selected.
        assert!(!p.svg.contains("second"));
    }

    #[test]
    fn a_selection_of_missing_shapes_exports_nothing() {
        assert_eq!(picture(&two_boxes(), &[999], true, &|_| None), None);
    }

    #[test]
    fn images_are_embedded_when_their_file_can_be_read() {
        let mut doc = Doc::default();
        add(
            &mut doc,
            json!({"op": "add", "type": "image", "x": 0, "y": 0, "w": 40, "h": 30, "path": "/tmp/a.png"}),
        );
        let embedded = picture(&doc, &[], true, &|path| {
            (path == "/tmp/a.png").then(|| "data:image/png;base64,AAAA".to_string())
        })
        .unwrap();
        assert!(embedded.svg.contains("<image "));
        assert!(embedded.svg.contains("href=\"data:image/png;base64,AAAA\""));
        let missing = picture(&doc, &[], true, &|_| None).unwrap();
        assert!(!missing.svg.contains("<image "));
        assert!(missing.svg.contains("image: a.png"));
    }

    #[test]
    fn file_names_come_from_the_canvas_name() {
        assert_eq!(file_name("Sketch 3", "png"), "Sketch 3.png");
        assert_eq!(file_name("  ", "svg"), "canvas.svg");
        assert_eq!(file_name("a/b:c", "svg"), "a-b-c.svg");
    }

    #[test]
    fn image_types_by_extension() {
        assert_eq!(image_mime("/x/a.PNG"), Some("image/png"));
        assert_eq!(image_mime("a.jpeg"), Some("image/jpeg"));
        assert_eq!(image_mime("a.svg"), Some("image/svg+xml"));
        assert_eq!(image_mime("a.txt"), None);
        assert_eq!(image_mime("noext"), None);
    }
}
