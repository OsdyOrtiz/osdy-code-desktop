//! Files for a manual export, published together in a destination the user chose.

use std::{fs, io, path::Path};

use gentle_core::manual::{
    Capture, Draft,
    export::{compose_rgba, grouped_steps, markdown, step_image_path},
};
use image::{DynamicImage, ImageDecoder as _, ImageEncoder as _, ImageFormat, ImageReader};

use super::{super::manual::new_grant as random_token, store};

pub(super) fn write(dest: &Path, draft: &Draft) -> io::Result<()> {
    let parent = dest
        .parent()
        .filter(|_| dest.file_name().is_some())
        .ok_or(io::ErrorKind::InvalidInput)?;
    check_destination(dest)?;
    let token = random_token().ok_or_else(|| io::Error::other("Could not name staging folder"))?;
    let staged = parent.join(format!(".manual-export-{token}.tmp"));
    fs::create_dir(&staged)?;

    let result = (|| {
        store::write(&staged.join("manual.md"), markdown(draft).as_bytes())?;
        fs::create_dir(staged.join("images"))?;
        for (_, steps) in grouped_steps(draft) {
            for (number, step) in steps {
                if let Some(capture) = &step.capture {
                    let mut file = fs::File::create_new(staged.join(step_image_path(number)))?;
                    render_png(capture, &mut file)?;
                    file.sync_all()?;
                }
            }
        }
        publish(&staged, dest)
    })();
    if result.is_err() {
        fs::remove_dir_all(staged)?;
    }
    result
}

pub(super) fn file_name(title: &str, extension: &str) -> String {
    let stem: String = title
        .trim()
        .chars()
        .take(60) // At most 240 UTF-8 bytes plus the extension.
        .map(|ch| {
            if ch.is_control() || "/\\:*?\"<>|".contains(ch) {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let stem = stem.trim_matches(['.', ' ']);
    let device = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].into_iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
    match (stem, reserved) {
        ("", _) => format!("manual.{extension}"),
        (_, true) => format!("_{stem}.{extension}"),
        _ => format!("{stem}.{extension}"),
    }
}

pub(super) fn render_pdf(draft: &Draft, year: u16) -> io::Result<Vec<u8>> {
    gentle_core::manual::pdf::pdf(draft, year).map_err(io::Error::other)
}

pub(super) fn write_pdf(
    dest: &Path,
    draft: &Draft,
    confirms_replacement: bool,
    render: fn(&Draft, u16) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    use gentle_core::usage::{stats::today, time::civil_from_days};

    write_file(dest, confirms_replacement, || {
        let (year, _, _) = civil_from_days(today(crate::features::usage::now_ms(), 0));
        render(draft, u16::try_from(year).map_err(io::Error::other)?)
    })
}

pub(super) fn write_docx(dest: &Path, draft: &Draft, confirms_replacement: bool) -> io::Result<()> {
    write_with_extension(dest, "docx", confirms_replacement, || {
        gentle_core::manual::docx::docx(draft)
    })
}

pub(super) fn write_png(
    dest: &Path,
    capture: &Capture,
    confirms_replacement: bool,
) -> io::Result<()> {
    write_with_extension(dest, "png", confirms_replacement, || {
        let mut bytes = Vec::new();
        render_png(capture, &mut bytes)?;
        Ok(bytes)
    })
}

pub(super) fn write_with_extension(
    dest: &Path,
    extension: &str,
    confirms_replacement: bool,
    render: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    if dest
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        write_file(dest, confirms_replacement, render)
    } else {
        let mut name = dest
            .file_name()
            .ok_or(io::ErrorKind::InvalidInput)?
            .to_os_string();
        name.push(".");
        name.push(extension);
        // The dialog did not confirm replacement at this adjusted path.
        write_file(&dest.with_file_name(name), false, render)
    }
}

fn write_file(
    dest: &Path,
    confirms_replacement: bool,
    render: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let parent = dest
        .parent()
        .filter(|_| dest.file_name().is_some())
        .ok_or(io::ErrorKind::InvalidInput)?;
    // Remember whether the selected path exists before the potentially slow render.
    let replace = match fs::symlink_metadata(dest) {
        Ok(meta) if confirms_replacement && meta.is_file() => true,
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(err) => return Err(err),
    };
    let bytes = render()?;
    let token = random_token().ok_or_else(|| io::Error::other("Could not name staging file"))?;
    let staged = parent.join(format!(".manual-export-{token}.tmp"));
    if let Err(err) = store::write(&staged, &bytes) {
        if err.kind() != io::ErrorKind::AlreadyExists {
            let _ = fs::remove_file(&staged);
        }
        return Err(err);
    }
    if replace {
        let result = fs::rename(&staged, dest);
        if result.is_err() {
            let _ = fs::remove_file(&staged);
        }
        result
    } else {
        // Plain rename can replace a file created during rendering. Link is
        // atomic too, but fails when the name already exists.
        let result = fs::hard_link(&staged, dest);
        let cleanup = fs::remove_file(&staged);
        result.and(cleanup)
    }
}

fn check_destination(dest: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(dest) {
        Ok(meta) if meta.is_dir() && fs::read_dir(dest)?.next().transpose()?.is_none() => Ok(true),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn publish(staged: &Path, dest: &Path) -> io::Result<()> {
    let exists = check_destination(dest)?;
    // Unix rename replaces an empty directory, but Windows rename doesn't.
    // Unlink only an empty directory there, after all export files are ready.
    let removed = cfg!(windows) && exists;
    if removed {
        fs::remove_dir(dest)?;
    }
    match fs::rename(staged, dest) {
        Err(err) => {
            if removed {
                let _ = fs::create_dir(dest);
            }
            Err(err)
        }
        Ok(()) => Ok(()),
    }
}

fn render_png(capture: &Capture, writer: impl io::Write) -> io::Result<()> {
    let invalid_image = |err| io::Error::new(io::ErrorKind::InvalidData, err);
    let decoder = ImageReader::with_format(io::Cursor::new(&capture.png), ImageFormat::Png)
        .into_decoder()
        .map_err(invalid_image)?;
    let [w, h] = capture.dimensions;
    if decoder.dimensions() != (w, h) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(invalid_image)?
        .into_rgba8();
    let ([width, height], cropped) =
        compose_rgba(capture, rgba.as_raw()).ok_or(io::ErrorKind::InvalidData)?;
    image::codecs::png::PngEncoder::new(writer)
        .write_image(&cropped, width, height, image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other)
}

#[cfg(test)]
pub(super) struct PdfRenderer(pub fn(&Draft, u16) -> io::Result<Vec<u8>>);

#[cfg(test)]
impl gpui_kit::Global for PdfRenderer {}

#[cfg(test)]
mod tests {
    use super::super::{BrowserView, ManualEditor, TestDraftData, store};
    use super::*;
    use gentle_core::manual::{Capture, Rectangle};
    use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::fs;

    fn captured_step(draft: &mut Draft) -> Vec<u8> {
        let mut original = io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 255]))
            .write_to(&mut original, ImageFormat::Png)
            .unwrap();
        let png = original.into_inner();
        draft.append_pending_step("g17", "Open settings".into(), None);
        draft.append_step(
            "g4",
            "Choose a theme".into(),
            Capture {
                png: png.clone(),
                dimensions: [8, 8],
                crop: Some(Rectangle {
                    x: 0.25,
                    y: 0.25,
                    width: 0.5,
                    height: 0.5,
                }),
                marks: vec![],
            },
        );
        png
    }

    #[test]
    fn manual_export_publishes_into_empty_folder_without_changing_original() {
        let dir = TestDraftData::new();
        let dest = dir.0.join("export");
        fs::create_dir(&dest).unwrap();
        let mut draft = Draft::default();
        let png = captured_step(&mut draft);
        store::save(&dir.0, &mut draft).unwrap();
        let id = draft.saved_id().unwrap();
        let original = fs::read_dir(dir.0.join("manual-drafts").join(id))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "png"))
            .unwrap();

        write(&dest, &draft).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("manual.md")).unwrap(),
            "# \n\n## 1. \n\n### 1.1. Open settings\n\n### 1.2. Choose a theme\n\n![Step 2](images/step-2.png)\n\n"
        );
        assert_eq!(fs::read_dir(dest.join("images")).unwrap().count(), 1);
        let image = image::open(dest.join("images/step-2.png"))
            .unwrap()
            .into_rgba8();
        assert_eq!(image.dimensions(), (4, 4));
        assert_eq!(*image.get_pixel(0, 0), Rgba([1, 2, 3, 255]));
        assert_eq!(fs::read(original).unwrap(), png);
        assert_eq!(draft.steps()[1].capture.as_ref().unwrap().png, png);
        assert!(!draft.is_dirty());
        assert_eq!(draft.saved_id(), Some(id));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn manual_step_png_renders_the_crop_and_marks_and_protects_the_destination() {
        use gentle_core::manual::Mark;

        let dir = TestDraftData::new();
        let mut draft = Draft::default();
        let original = captured_step(&mut draft);
        let crop = draft.steps()[1].capture.as_ref().unwrap().crop;
        assert_eq!(
            draft.annotate_step(
                "step-g4",
                crop,
                vec![Mark::Arrow {
                    from: [0.25, 0.5],
                    to: [0.75, 0.5]
                }]
            ),
            Ok(true)
        );
        let capture = draft.steps()[1].capture.as_ref().unwrap();
        let picked = dir.0.join("capture");
        let png = picked.with_extension("png");
        let markdown = dir.0.join("manual");
        write_png(&picked, capture, false).unwrap();
        write(&markdown, &draft).unwrap();
        let bytes = fs::read(&png).unwrap();
        assert_eq!(bytes, fs::read(markdown.join(step_image_path(2))).unwrap());
        let rendered = image::load_from_memory(&bytes).unwrap().into_rgba8();
        assert_eq!(rendered.dimensions(), (4, 4));
        assert!(rendered.pixels().any(|p| p.0 == [0xd7, 0x28, 0x2f, 255]));
        assert_eq!(capture.png, original);
        assert_eq!(
            write_png(&picked, capture, true).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            write_png(&png, capture, false).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&png).unwrap(), bytes);
        fs::write(&png, b"replaced").unwrap();
        write_png(&png, capture, true).unwrap();
        assert_eq!(fs::read(&png).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn manual_export_images_match_grouped_markdown_and_not_capture_order() {
        use gentle_core::manual::Pairing;

        let dir = TestDraftData::new();
        let dest = dir.0.join("export");
        let mut draft = Draft::default();
        draft.edit_title("Guide".into());
        let first = draft
            .create_process("Setup".into(), "Prepare.".into())
            .unwrap();
        let second = draft
            .create_process("Review".into(), "Check.".into())
            .unwrap();
        let capture = |color| {
            let mut png = io::Cursor::new(Vec::new());
            RgbaImage::from_pixel(1, 1, Rgba(color))
                .write_to(&mut png, ImageFormat::Png)
                .unwrap();
            Capture {
                png: png.into_inner(),
                dimensions: [1, 1],
                crop: None,
                marks: vec![],
            }
        };
        let blue = [0, 0, 255, 255];
        let red = [255, 0, 0, 255];
        draft
            .append_step_to(
                second,
                "g1",
                "Review summary".into(),
                Some(capture(blue)),
                Pairing::Confirmed,
            )
            .unwrap();
        draft
            .append_step_to(first, "g2", "Open settings".into(), None, Pairing::Pending)
            .unwrap();
        draft
            .append_step_to(
                first,
                "g3",
                "Choose theme".into(),
                Some(capture(red)),
                Pairing::Confirmed,
            )
            .unwrap();

        write(&dest, &draft).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("manual.md")).unwrap(),
            concat!(
                "# Guide\n\n## 1. Setup\n\nPrepare\\.\n\n",
                "### 1.1. Open settings\n\n### 1.2. Choose theme\n\n",
                "![Step 2](images/step-2.png)\n\n",
                "## 2. Review\n\nCheck\\.\n\n### 2.1. Review summary\n\n",
                "![Step 3](images/step-3.png)\n\n",
            ),
        );
        assert_eq!(fs::read_dir(dest.join("images")).unwrap().count(), 2);
        for (number, color) in [(2, red), (3, blue)] {
            let png = image::open(dest.join(step_image_path(number)))
                .unwrap()
                .into_rgba8();
            assert_eq!(*png.get_pixel(0, 0), Rgba(color));
        }
        assert!(draft.is_dirty());
        assert_eq!(draft.saved_id(), None);
        assert_eq!(draft.last_step_number(), 3);
    }

    #[test]
    fn manual_export_refuses_a_non_empty_destination() {
        let dir = TestDraftData::new();
        let dest = dir.0.join("export");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("original"), b"keep").unwrap();
        let mut draft = Draft::default();
        captured_step(&mut draft);

        assert_eq!(
            write(&dest, &draft).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(dest.join("original")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        assert!(draft.is_dirty());
    }

    #[test]
    fn manual_export_cleans_staging_after_a_later_image_fails() {
        let dir = TestDraftData::new();
        let dest = dir.0.join("export");
        let mut draft = Draft::default();
        captured_step(&mut draft);
        draft.append_step(
            "g5",
            "Invalid capture".into(),
            Capture {
                png: b"broken".to_vec(),
                dimensions: [8, 8],
                crop: None,
                marks: vec![],
            },
        );

        assert_eq!(
            write(&dest, &draft).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
        assert!(draft.is_dirty());
        assert_eq!(draft.steps()[2].capture.as_ref().unwrap().png, b"broken");
    }

    #[gpui::test]
    fn manual_export_pdf_footer_exports_the_same_clean_draft_as_markdown(cx: &mut TestAppContext) {
        use gentle_core::manual::Mark;

        let dir = TestDraftData::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            view.update(cx, |view, _| {
                let draft = view.manual_draft_mut();
                draft.edit_title("Synthetic guide".into());
                draft
                    .create_process("Settings".into(), "Overview".into())
                    .unwrap();
                for (i, instruction) in ["Open settings", "Choose a theme"].into_iter().enumerate()
                {
                    let mut png = io::Cursor::new(Vec::new());
                    RgbaImage::from_pixel(80, 60, Rgba([i as u8, 2, 3, 255]))
                        .write_to(&mut png, ImageFormat::Png)
                        .unwrap();
                    draft.append_step(
                        &format!("g{}", i + 1),
                        instruction.into(),
                        Capture {
                            png: png.into_inner(),
                            dimensions: [80, 60],
                            crop: Some(Rectangle {
                                x: 0.1,
                                y: 0.1,
                                width: 0.8,
                                height: 0.8,
                            }),
                            marks: vec![Mark::Arrow {
                                from: [0.2, 0.3],
                                to: [0.5, 0.6],
                            }],
                        },
                    );
                }
                store::save(&dir.0, draft).unwrap();
            });
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let browser = browser.unwrap();
        let snapshot = |cx: &mut VisualTestContext| {
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert!(!draft.is_dirty());
                (
                    draft.saved_id().unwrap().to_owned(),
                    draft
                        .encode_document(|capture| format!("capture-{:064x}.png", capture.png[0]))
                        .unwrap(),
                    draft
                        .steps()
                        .iter()
                        .map(|step| step.capture.as_ref().unwrap().png.clone())
                        .collect::<Vec<_>>(),
                )
            })
        };
        let before = snapshot(cx);
        let markdown = dir.0.join("markdown");
        click_export(cx, "manual-editor-export");
        cx.simulate_new_path_selection(|_| Some(markdown.clone()));
        cx.run_until_parked();
        assert_eq!(
            fs::read_to_string(markdown.join("manual.md")).unwrap(),
            "# Synthetic guide\n\n## 1. Settings\n\nOverview\n\n### 1.1. Open settings\n\n![Step 1](images/step-1.png)\n\n### 1.2. Choose a theme\n\n![Step 2](images/step-2.png)\n\n"
        );
        assert_eq!(fs::read_dir(markdown.join("images")).unwrap().count(), 2);
        for step in 1..=2 {
            assert!(markdown.join(step_image_path(step)).is_file());
        }

        let path = dir.0.join("guide.pdf");
        click_export(cx, "manual-editor-export-pdf");
        assert!(cx.did_prompt_for_new_path());
        click_export(cx, "manual-editor-export-pdf");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        assert!(
            !cx.did_prompt_for_new_path(),
            "busy click queued a second picker"
        );
        assert!(fs::read(path).unwrap().starts_with(b"%PDF"));
        assert_eq!(snapshot(cx), before);

        click_export(cx, "manual-editor-export-pdf");
        assert!(
            cx.did_prompt_for_new_path(),
            "export button should be ready again"
        );
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
        assert_eq!(snapshot(cx), before);
    }

    #[gpui::test]
    fn manual_export_pdf_reports_render_failure_and_writes_nothing(cx: &mut TestAppContext) {
        let dir = TestDraftData::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            cx.set_global(PdfRenderer(|_, _| Err(io::Error::other("render failed"))));
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            // The editor holds the tab weakly; keep it alive like a real pane.
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let _browser = browser;
        click_export(cx, "manual-editor-export-pdf");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(dir.0.join("guide.pdf")));
        cx.run_until_parked();
        assert!(cx.debug_bounds("Could not export manual.").is_some());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    #[gpui::test]
    fn manual_export_word_uses_click_time_draft_through_picker(cx: &mut TestAppContext) {
        let dir = TestDraftData::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            view.update(cx, |view, _| {
                let draft = view.manual_draft_mut();
                draft.edit_title("Unsaved guide".into());
                captured_step(draft);
            });
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let browser = browser.unwrap();
        let click = |cx: &mut VisualTestContext| {
            click_export(cx, "manual-editor-export-word");
            assert!(cx.did_prompt_for_new_path());
        };
        click(cx);
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);

        click(cx);
        let snapshot = browser.read_with(cx, |view, _| {
            gentle_core::manual::export::snapshot(view.manual_draft())
        });
        browser.update(cx, |view, _| {
            view.manual_draft_mut().edit_title("Later edit".into());
        });
        let dest = dir.0.join("guide.docx");
        cx.simulate_new_path_selection(|_| Some(dir.0.join("guide")));
        cx.run_until_parked();
        let bytes = fs::read(&dest).unwrap();
        assert_eq!(bytes, gentle_core::manual::docx::docx(&snapshot).unwrap());

        click(cx);
        cx.simulate_new_path_selection(|_| Some(dest.clone()));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("Choose a new file name to export the Word document.")
                .is_some()
        );
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        browser.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(draft.is_dirty());
            assert_eq!(draft.saved_id(), None);
            assert_eq!(draft.title(), "Later edit");
            assert_eq!(draft.steps().len(), 2);
        });

        browser.update(cx, |view, _| {
            view.manual_draft_mut().append_step(
                "g18",
                "Invalid capture".into(),
                Capture {
                    png: b"broken".to_vec(),
                    dimensions: [8, 8],
                    crop: None,
                    marks: vec![],
                },
            );
        });
        click(cx);
        cx.simulate_new_path_selection(|_| Some(dir.0.join("invalid.docx")));
        cx.run_until_parked();
        assert!(cx.debug_bounds("Could not export manual.").is_some());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        assert_eq!(fs::read(dest).unwrap(), bytes);
    }

    #[gpui::test]
    fn manual_step_actions_work_on_cards_and_the_step_screen(cx: &mut TestAppContext) {
        let data = TestDraftData::new();
        let dir = data.0.clone();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            cx.set_global(data);
            let view = cx.new(|cx| BrowserView::new(dir.clone(), window, cx));
            view.update(cx, |view, _| {
                let draft = view.manual_draft_mut();
                captured_step(draft);
                draft.edit_step_text("step-g4", "Choose a theme".into(), "A note".into());
                store::save(&dir, draft).unwrap();
            });
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let browser = browser.unwrap();
        cx.run_until_parked();
        assert!(cx.debug_bounds("manual-add-capture-step-g4").is_some());
        click_export(cx, "manual-card-download-step-g17");
        assert!(!cx.did_prompt_for_new_path());
        click_export(cx, "manual-card-download-step-g4");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        click_export(cx, "manual-card-duplicate-step-g4");
        assert!(cx.debug_bounds("manual-editor-add-capture").is_none());
        let (first_copy, first_number) = browser.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(draft.is_dirty());
            assert_eq!(draft.steps().len(), 3);
            assert!(draft.last_step_number() > 17);
            let id = format!("step-g{}", draft.last_step_number());
            assert_eq!(draft.steps()[2].id, id);
            (id, draft.last_step_number())
        });
        click_export(cx, "manual-image-edit-step-g4");
        click_export(cx, "manual-step-download-step-g4");
        assert!(cx.did_prompt_for_new_path());
        let dest = dir.join("picked");
        cx.simulate_new_path_selection(|_| Some(dest.clone()));
        cx.run_until_parked();
        assert_eq!(image::open(dest.with_extension("png")).unwrap().width(), 4);
        click_export(cx, "manual-step-duplicate-step-g4");
        click_export(cx, "manual-step-save");
        let id = browser.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(!draft.is_dirty());
            draft.saved_id().unwrap().to_owned()
        });
        let saved = store::load(&dir, &id).unwrap();
        assert!(saved.last_step_number() > first_number);
        let second_copy = format!("step-g{}", saved.last_step_number());
        assert_eq!(
            saved
                .steps()
                .iter()
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>(),
            [
                "step-g17",
                "step-g4",
                second_copy.as_str(),
                first_copy.as_str()
            ]
        );
        let captures = &saved.steps()[1..];
        assert!(captures.iter().all(|step| step.notes == "A note"));
        let stored_pngs = fs::read_dir(dir.join("manual-drafts").join(id))
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "png")
            })
            .count();
        assert_eq!(stored_pngs, 1);
        let dest = dir.join("export");
        write(&dest, &saved).unwrap();
        let expected = fs::read(dest.join(step_image_path(2))).unwrap();
        assert_eq!(fs::read(dest.join(step_image_path(3))).unwrap(), expected);
        assert_eq!(fs::read(dest.join(step_image_path(4))).unwrap(), expected);
    }

    fn click_export(cx: &mut VisualTestContext, id: &'static str) {
        cx.run_until_parked();
        let at = cx.debug_bounds(id).expect("manual export footer").center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn manual_export_footer_uses_the_native_picker_and_keeps_the_draft_dirty(
        cx: &mut TestAppContext,
    ) {
        let dir = TestDraftData::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            view.update(cx, |view, _| {
                let draft = view.manual_draft_mut();
                draft.edit_title("Edited title".into());
                draft
                    .create_process("Settings".into(), "Overview".into())
                    .unwrap();
                captured_step(draft);
            });
            browser = Some(view.clone());
            ManualEditor::new(&view, window, cx)
        });
        let browser = browser.unwrap();
        let click = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let at = cx
                .debug_bounds("manual-editor-export")
                .expect("Export Markdown footer")
                .center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
            assert!(cx.did_prompt_for_new_path());
        };

        let dest = dir.0.join("export");
        click(cx);
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        assert!(!dest.exists());
        click(cx);
        cx.simulate_new_path_selection(|_| Some(dest.clone()));
        cx.run_until_parked();
        assert!(
            fs::read_to_string(dest.join("manual.md"))
                .unwrap()
                .starts_with("# Edited title\n\n## 1. Settings\n\nOverview\n")
        );
        assert!(dest.join("images/step-2.png").is_file());
        click(cx);
        cx.simulate_new_path_selection(|_| Some(dest.clone()));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("Manual export requires an empty folder.")
                .is_some()
        );
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 2);
        browser.read_with(cx, |view, _| {
            let draft = view.manual_draft();
            assert!(draft.is_dirty());
            assert!(draft.saved_id().is_none());
            assert_eq!(draft.title(), "Edited title");
            assert_eq!(draft.steps().len(), 2);
        });
    }
}
