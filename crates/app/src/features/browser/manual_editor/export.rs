//! Files for a manual export, published together in a destination the user chose.

use std::{fs, io, path::Path};

use gentle_core::manual::{
    Capture, Draft,
    export::{compose_rgba, markdown, step_image_path},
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
        for (index, step) in draft.steps().iter().enumerate() {
            if let Some(capture) = &step.capture {
                write_image(&staged.join(step_image_path(index + 1)), capture)?;
            }
        }
        publish(&staged, dest)
    })();
    if result.is_err() {
        fs::remove_dir_all(staged)?;
    }
    result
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

fn write_image(path: &Path, capture: &Capture) -> io::Result<()> {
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
    let mut file = fs::File::create_new(path)?;
    image::codecs::png::PngEncoder::new(&mut file)
        .write_image(&cropped, width, height, image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other)?;
    file.sync_all()
}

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
            "# \n\n## 1. Open settings\n\n## 2. Choose a theme\n\n![Step 2](images/step-2.png)\n\n"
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
    fn manual_export_footer_uses_the_native_picker_and_keeps_the_draft_dirty(
        cx: &mut TestAppContext,
    ) {
        let dir = TestDraftData::new();
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(dir.0.clone(), window, cx));
            view.update(cx, |view, _| {
                view.manual_draft_mut()
                    .edit_manual_text("Edited title".into(), "Intro".into());
                captured_step(view.manual_draft_mut());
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
                .starts_with("# Edited title\n\nIntro\n")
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
