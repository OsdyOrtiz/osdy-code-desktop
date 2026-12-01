//! Manual evidence on an already authorized, visible browser surface.

use std::time::{Duration, Instant};

use gentle_core::browser::{Target, error};
use gentle_core::manual::{Capture, Mark, Rectangle};
use gentle_core::manual_browser::{SETTLE_ANIMATIONS, VIEWPORT};
use gpui_kit::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{WebSurface, automation};

#[cfg(all(test, unix))]
pub(in crate::features) struct Fixture {
    pub operations: Vec<String>,
    pub shot: Option<super::Shot>,
    pub before: Value,
    pub after: Value,
}

pub(in crate::features) const GRANT_ENV: &str = "GENTLE_BROWSER_MANUAL_GRANT";

pub(in crate::features) fn new_grant() -> Option<String> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::features) enum Placement {
    Native { epoch: u64, frame: [f64; 4] },
    External(u64),
}

impl Placement {
    fn raster(self, viewport: [f64; 2], dpr: f64) -> Option<[f64; 2]> {
        match self {
            Self::Native { .. } => None,
            Self::External(_) => Some(viewport.map(|css| (css * dpr).round())),
        }
    }
}

pub(super) fn matching_frame(actual: [f64; 4], expected: Bounds<Pixels>, scale: f64) -> bool {
    let expected = [
        expected.left(),
        expected.top(),
        expected.size.width,
        expected.size.height,
    ];
    scale.is_finite()
        && scale > 0.
        && actual[2] > 0.
        && actual[3] > 0.
        && actual
            .into_iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - f64::from(expected.as_f32()) * scale).abs() <= 1.)
}

pub(in crate::features) fn hidden(op: &str) -> Value {
    error(
        "unsupported",
        format!("{op} requires an unobstructed browser viewport"),
    )
}

pub(in crate::features) fn changed() -> Value {
    error(
        "changed",
        "The page or browser viewport changed during manual capture",
    )
}

#[derive(Deserialize, PartialEq)]
struct Measurement {
    viewport: [f64; 2],
    rect: [f64; 4],
    // Visual viewport size, document scroll, and device pixel ratio.
    view: [f64; 5],
}

fn proportional([w, h]: [f64; 2], [rw, rh]: [f64; 2]) -> bool {
    let scale = rw / w;
    // Both the CSS viewport and the native raster can round to a pixel.
    (rh - h * scale).abs() <= 1. + scale
}

impl Measurement {
    fn mark(&self, place: Placement) -> Result<Rectangle, Value> {
        let [w, h] = self.viewport;
        let [left, top, width, height] = self.rect;
        let [visual_w, visual_h, _, _, dpr] = self.view;
        let matches_viewport = match place {
            Placement::Native {
                frame: [_, _, native_w, native_h],
                ..
            } => proportional(self.viewport, [native_w, native_h]),
            Placement::External(_) => self.viewport == VIEWPORT.map(f64::from),
        };
        if !self
            .rect
            .iter()
            .chain(&self.viewport)
            .chain(&self.view)
            .all(|v| v.is_finite())
            || w <= 0.
            || h <= 0.
            || dpr <= 0.
            || visual_w <= 0.
            || visual_h <= 0.
            || left < 0.
            || top < 0.
            || width <= 0.
            || height <= 0.
            || left + width > w.min(visual_w)
            || top + height > h.min(visual_h)
            || !matches_viewport
        {
            return Err(hidden("record_step"));
        }
        let x = (left / w).clamp(0., 1.);
        let y = (top / h).clamp(0., 1.);
        // Separately dividing the origin and extent can round their sum above 1.
        let mark = Rectangle {
            x,
            y,
            width: (width / w).min(1. - x),
            height: (height / h).min(1. - y),
        };
        if !mark.in_bounds() {
            return Err(hidden("record_step"));
        }
        Ok(mark)
    }
}

fn viewport_png(
    png: Vec<u8>,
    viewport: [f64; 2],
    raster: Option<[f64; 2]>,
    marks: Vec<Rectangle>,
) -> Result<Capture, Value> {
    let invalid = || {
        error(
            "unsupported",
            "The manual screenshot is not a matching viewport PNG",
        )
    };
    let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|_| invalid())?;
    let dimensions = [image.width(), image.height()];
    if viewport.iter().any(|size| !size.is_finite() || *size <= 0.)
        || dimensions.contains(&0)
        || match raster {
            Some(raster) => {
                viewport != VIEWPORT.map(f64::from) || raster != dimensions.map(f64::from)
            }
            None => !proportional(viewport, dimensions.map(f64::from)),
        }
    {
        return Err(invalid());
    }
    Ok(Capture {
        png,
        dimensions,
        crop: None,
        marks: marks.into_iter().map(Mark::Rect).collect(),
    })
}

#[derive(Deserialize, Serialize, PartialEq)]
pub(in crate::features) struct CaptureContext {
    document: String,
    url: String,
    scroll: [f64; 2],
    viewport: [f64; 8],
    revision: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::features) enum MarkSkipped {
    BadTarget,
    NotFound,
    Hidden,
    Covered,
    OutsideViewport,
    Frame,
    Changed,
}

#[derive(Deserialize)]
struct Prepared {
    context: CaptureContext,
    mark: Option<Measurement>,
    mark_skipped: Option<MarkSkipped>,
    retained: Option<String>,
}

pub(in crate::features) async fn capture_before_action(
    surface: &Entity<WebSurface>,
    target: Option<Target>,
    check: impl Fn(&mut AsyncWindowContext) -> Result<Placement, Value>,
    cx: &mut AsyncWindowContext,
) -> Result<
    (
        Placement,
        Option<(Capture, CaptureContext)>,
        Option<MarkSkipped>,
    ),
    Value,
> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let placement = check(cx)?;
    let target = target.map(|target| target.to_json());
    let mut before: Prepared =
        measure(surface, "capturePrepare", json!([target]), deadline, cx).await?;
    let retained = before.retained.take();
    if let Placement::External(identity) = placement {
        settle_animations(surface, identity, cx).await?;
        let now = check(cx)?;
        if now != placement {
            return Ok((now, None, Some(MarkSkipped::Changed)));
        }
        let settled: Prepared =
            measure(surface, "captureMeasure", json!([retained]), deadline, cx).await?;
        if settled.context.document != before.context.document
            || settled.context.url != before.context.url
        {
            return Err(changed());
        }
        if settled.mark.is_some() || settled.mark_skipped.is_some() {
            before = settled;
        } else {
            // No node or an inconclusive measurement. Keep any first
            // candidate, but require the PNG recheck to confirm its exact
            // geometry on the retained node in the settled context.
            before.context = settled.context;
        }
    }
    let now = check(cx)?;
    if now != placement {
        return Ok((now, None, Some(MarkSkipped::Changed)));
    }
    let png = page_png(surface, "capture_step", placement, deadline, cx).await;
    let now = check(cx)?;
    if now != placement {
        return Ok((now, None, Some(MarkSkipped::Changed)));
    }
    let [width, height, _, _, offset_x, offset_y, scale, dpr] = before.context.viewport;
    if matches!(placement, Placement::External(_))
        && (scale != 1. || offset_x != 0. || offset_y != 0.)
    {
        return Err(changed());
    }
    let viewport = [width, height];
    let raster = placement.raster(viewport, dpr);
    let mark = before
        .mark
        .as_ref()
        .and_then(|mark| mark.mark(placement).ok());
    let capture = cx
        .background_executor()
        .spawn(async move { viewport_png(png?, viewport, raster, mark.into_iter().collect()) })
        .await;
    let retained =
        retained.filter(|_| mark.is_some() && matches!(placement, Placement::External(_)));
    let (after, same_mark) = if let Some(retained) = retained {
        let after: Result<Prepared, _> =
            measure(surface, "captureRecheck", json!([retained]), deadline, cx).await;
        let same_mark = after.as_ref().is_ok_and(|after| after.mark == before.mark);
        (after.map(|after| after.context), same_mark)
    } else {
        (
            measure(surface, "captureRecheck", json!([]), deadline, cx).await,
            true,
        )
    };
    let now = check(cx)?;
    if now != placement || after.as_ref() != Ok(&before.context) {
        return Ok((now, None, Some(MarkSkipped::Changed)));
    }
    let mut capture = capture?;
    let mark_skipped = if !same_mark {
        capture.marks.clear();
        Some(MarkSkipped::Changed)
    } else if mark.is_none() {
        Some(before.mark_skipped.unwrap_or(if before.mark.is_some() {
            MarkSkipped::OutsideViewport
        } else {
            MarkSkipped::Changed
        }))
    } else {
        None
    };
    Ok((now, Some((capture, before.context)), mark_skipped))
}

/// Check the owning workspace, pair and actual placement at each boundary.
/// The caller rechecks once more in the same update as the append.
pub(in crate::features) async fn capture(
    surface: &Entity<WebSurface>,
    target: Target,
    check: impl Fn(&mut AsyncWindowContext) -> Result<Placement, Value>,
    cx: &mut AsyncWindowContext,
) -> Result<(Placement, Capture), Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let placement = check(cx)?;
    let still_placed = |cx: &mut AsyncWindowContext| {
        if Instant::now() >= deadline {
            return Err(error(
                "timeout",
                "The manual capture did not finish in time",
            ));
        }
        if check(cx)? != placement {
            return Err(changed());
        }
        Ok(())
    };
    let id = automation::next_id();
    let prepared: Option<Measurement> = measure(
        surface,
        "manualPrepare",
        json!([
            id,
            target.to_json(),
            matches!(placement, Placement::External(_))
        ]),
        deadline,
        cx,
    )
    .await?;
    still_placed(cx)?;
    let before: Measurement = if let Placement::External(identity) = placement {
        settle_animations(surface, identity, cx).await?;
        still_placed(cx)?;
        // Keep the original element and document for the final check.
        let measured = measure(surface, "manualMeasure", json!([id]), deadline, cx).await?;
        still_placed(cx)?;
        measured
    } else {
        prepared.ok_or_else(|| hidden("record_step"))?
    };
    let mark = before.mark(placement)?;
    let png = page_png(surface, "record_step", placement, deadline, cx).await?;
    still_placed(cx)?;
    // Finish decoding before the final page check, so document drift while
    // decoding cannot pass it. The PNG never goes through a file.
    let viewport = before.viewport;
    let raster = placement.raster(viewport, before.view[4]);
    let capture = cx
        .background_executor()
        .spawn(async move { viewport_png(png, viewport, raster, vec![mark]) })
        .await?;
    still_placed(cx)?;
    let after = measure(surface, "manualRecheck", json!([id]), deadline, cx).await?;
    still_placed(cx)?;
    if before != after {
        return Err(changed());
    }
    Ok((placement, capture))
}

fn external_page(
    surface: &Entity<WebSurface>,
    identity: u64,
    cx: &AsyncWindowContext,
) -> Result<super::chrome::Page, Value> {
    surface
        .read_with(cx, |surface, _| surface.external_page().cloned())
        .filter(|page| page.identity() == identity)
        .ok_or_else(changed)
}

async fn settle_animations(
    surface: &Entity<WebSurface>,
    identity: u64,
    cx: &AsyncWindowContext,
) -> Result<(), Value> {
    let page = external_page(surface, identity, cx)?;
    page.evaluate(SETTLE_ANIMATIONS)
        .await
        .map(|_| ())
        .map_err(automation::cdp_error)
}

async fn page_png(
    surface: &Entity<WebSurface>,
    op: &str,
    placement: Placement,
    deadline: Instant,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<u8>, Value> {
    if let Placement::External(identity) = placement {
        let page = external_page(surface, identity, cx)?;
        // Keep the screenshot on the original session, not its replacement.
        let picture = cx
            .background_executor()
            .spawn(async move { page.screenshot().await });
        let timer = cx
            .background_executor()
            .timer(deadline.saturating_duration_since(Instant::now()));
        return smol::future::or(
            async { picture.await.map_err(automation::cdp_error) },
            async {
                timer.await;
                Err(error("timeout", "No picture of the manual step came"))
            },
        )
        .await;
    }
    let (tx, rx) = async_channel::bounded(1);
    let done: super::Shot = Box::new(move |png| {
        let _ = tx.try_send(png);
    });
    if !surface.read_with(cx, |surface, _| {
        #[cfg(all(test, unix))]
        if let Some(fixture) = &surface.manual_fixture {
            let mut fixture = fixture.borrow_mut();
            fixture.operations.push("screenshot".into());
            assert!(fixture.shot.replace(done).is_none());
            return true;
        }
        surface.screenshot(done)
    }) {
        return Err(hidden(op));
    }
    let timer = cx
        .background_executor()
        .timer(Duration::from_secs(15).min(deadline.saturating_duration_since(Instant::now())));
    smol::future::or(async { rx.recv().await.ok() }, async {
        timer.await;
        None
    })
    .await
    .ok_or_else(|| error("timeout", "No picture of the manual step came"))?
    .map_err(|_| error("failed", "Could not capture the manual step"))
}

async fn measure<T: DeserializeOwned>(
    surface: &Entity<WebSurface>,
    name: &str,
    args: Value,
    deadline: Instant,
    cx: &mut AsyncWindowContext,
) -> Result<T, Value> {
    let op = if name.starts_with("capture") {
        "capture_step"
    } else {
        "record_step"
    };
    #[cfg(all(test, unix))]
    if let Some(response) = surface.read_with(cx, |surface, _| {
        let mut fixture = surface.manual_fixture.as_ref()?.borrow_mut();
        fixture.operations.push(name.into());
        Some(match name {
            "manualPrepare" | "capturePrepare" => fixture.before.clone(),
            "captureRecheck" => fixture.after["context"].clone(),
            _ => fixture.after.clone(),
        })
    }) {
        return serde_json::from_value(response).map_err(|_| hidden(op));
    }
    let answer = automation::call(surface, name, args, deadline, cx).await?;
    serde_json::from_value(answer["ok"].clone()).map_err(|_| hidden(op))
}

#[cfg(test)]
mod tests {
    use super::{Measurement, Placement, viewport_png};
    use gentle_core::manual::{Draft, Mark};
    use std::io::Cursor;

    #[test]
    fn manual_edge_aligned_capture_remains_saveable() {
        let measurement = Measurement {
            viewport: [320., 200.],
            rect: [0.9, 20., 319.1, 40.],
            view: [320., 200., 0., 0., 1.],
        };
        let mark = measurement
            .mark(Placement::Native {
                epoch: 0,
                frame: [0., 0., 320., 200.],
            })
            .unwrap();
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(320, 200)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let capture = viewport_png(png.clone(), measurement.viewport, None, vec![mark]).unwrap();
        let mut draft = Draft::default();
        let id = draft.append_step("g1", "Continue".into(), capture);
        let file = format!("capture-{}.png", "0".repeat(64));
        let bytes = draft
            .encode_document(|_| file.clone())
            .expect("edge-touching capture can be saved");
        let reopened = Draft::decode_document("fixture".into(), &bytes, |name, size, _| {
            assert_eq!(name, file);
            assert_eq!(size, [320, 200]);
            Some(png.clone())
        })
        .expect("saved edge-touching capture can be reopened");
        let [step] = reopened.steps() else {
            panic!("expected one step");
        };
        assert_eq!(step.id, id);
        let capture = step.capture.as_ref().unwrap();
        assert_eq!(capture.png, png);
        let [Mark::Rect(rect)] = capture.marks.as_slice() else {
            panic!("expected the measured rectangle");
        };
        assert_eq!(rect.x + rect.width, 1.);
    }
}
