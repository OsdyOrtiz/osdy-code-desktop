//! Offline corporate PDF export for the manual draft.

use std::{collections::HashMap, fmt, io::Cursor};

use image::{ImageDecoder, ImageEncoder};
use serde_json::{Value, json};
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime};
use typst::layout::PagedDocument;
use typst::syntax::{FileId, Source, VirtualPath};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, World};

use super::{Capture, Draft, document::valid_capture, export};

const TEMPLATE: &str = include_str!("pdf/manual.typ");
const ART: [(&str, &[u8]); 4] = [
    (
        "cover.jpg",
        include_bytes!("../../../../assets/manual-template/cover.jpg"),
    ),
    (
        "body.jpg",
        include_bytes!("../../../../assets/manual-template/body.jpg"),
    ),
    (
        "contents.jpeg",
        include_bytes!("../../../../assets/manual-template/contents.jpeg"),
    ),
    (
        "intro.png",
        include_bytes!("../../../../assets/manual-template/intro.png"),
    ),
];
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../../../assets/manual-template/NunitoSans-Regular.ttf"),
    include_bytes!("../../../../assets/manual-template/NunitoSans-Bold.ttf"),
    include_bytes!("../../../../assets/manual-template/Carlito-Regular.ttf"),
    include_bytes!("../../../../assets/manual-template/Carlito-Bold.ttf"),
];

#[derive(Debug)]
pub enum PdfError {
    Capture(usize),
    Typst(String),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capture(step) => write!(f, "Could not render the capture for step {step}"),
            Self::Typst(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PdfError {}

/// Generate the corporate PDF entirely in memory. The caller supplies the
/// export year so this function needs neither a clock nor filesystem access.
pub fn pdf(draft: &Draft, year: u16) -> Result<Vec<u8>, PdfError> {
    let doc = layout(draft, year)?;
    typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default()).map_err(typst_error)
}

fn typst_error(errors: impl IntoIterator<Item = SourceDiagnostic>) -> PdfError {
    let messages = errors
        .into_iter()
        .map(|err| err.message.to_string())
        .collect::<Vec<_>>();
    PdfError::Typst(messages.join("; "))
}

fn layout(draft: &Draft, year: u16) -> Result<PagedDocument, PdfError> {
    let mut assets: HashMap<_, _> = ART
        .into_iter()
        .map(|(name, bytes)| (file_id(name), Bytes::new(bytes)))
        .collect();
    let mut processes = Vec::with_capacity(draft.processes().len());
    for (process, grouped_steps) in export::grouped_steps(draft) {
        let mut steps = Vec::with_capacity(grouped_steps.len());
        for (number, step) in grouped_steps {
            let mut image = Value::Null;
            if let Some(capture) = &step.capture {
                let (png, aspect) = render_capture(capture).ok_or(PdfError::Capture(number))?;
                let path = export::step_image_path(number);
                assets.insert(file_id(&path), Bytes::new(png));
                image = json!({"path": path, "aspect": aspect});
            }
            steps.push(
                json!({"instruction": step.instruction, "notes": step.notes, "image": image}),
            );
        }
        processes.push(
            json!({"title": process.title, "description": process.description, "steps": steps}),
        );
    }
    // Draft text remains data: the static template reads JSON and only uses
    // strings as text, never as Typst source, filenames, or markup.
    let data = json!({"title": draft.title(), "year": year, "processes": processes});
    assets.insert(
        file_id("draft.json"),
        Bytes::new(data.to_string().into_bytes()),
    );

    let fonts = FONTS.map(|bytes| Font::new(Bytes::new(bytes), 0).expect("bundled manual font"));
    let world = ManualWorld {
        source: Source::new(file_id("manual.typ"), TEMPLATE.into()),
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
        assets,
    };
    typst::compile::<PagedDocument>(&world)
        .output
        .map_err(typst_error)
}

pub(super) fn render_capture(capture: &Capture) -> Option<(Vec<u8>, f64)> {
    if !valid_capture(capture) {
        return None;
    }
    let decoder = image::codecs::png::PngDecoder::new(Cursor::new(&capture.png)).ok()?;
    let [width, height] = capture.dimensions;
    if decoder.dimensions() != (width, height) {
        return None;
    }
    let rgba = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8();
    let ([width, height], pixels) = export::compose_rgba(capture, rgba.as_raw())?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some((png, f64::from(width) / f64::from(height)))
}

struct ManualWorld {
    source: Source,
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: [Font; FONTS.len()],
    assets: HashMap<FileId, Bytes>,
}

fn file_id(name: &str) -> FileId {
    FileId::new(None, VirtualPath::new(name))
}

fn missing(id: FileId) -> FileError {
    FileError::NotFound(id.vpath().as_rooted_path().to_owned())
}

impl World for ManualWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        (id == self.main())
            .then(|| self.source.clone())
            .ok_or_else(|| missing(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.assets.get(&id).cloned().ok_or_else(|| missing(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, _: Option<i64>) -> Option<Datetime> {
        None
    }
}

#[cfg(test)]
mod tests;
