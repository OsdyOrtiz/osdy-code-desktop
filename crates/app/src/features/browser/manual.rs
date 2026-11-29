//! Manual evidence on an already authorized, visible browser surface.

use std::time::{Duration, Instant};

use gentle_core::browser::{Target, error};
use gentle_core::manual::{Capture, Rectangle};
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
pub(in crate::features) struct Placement {
    pub epoch: u64,
    pub frame: [f64; 4],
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
        let [_, _, native_w, native_h] = place.frame;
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
            || !proportional(self.viewport, [native_w, native_h])
        {
            return Err(hidden("record_step"));
        }
        Ok(Rectangle {
            x: left / w,
            y: top / h,
            width: width / w,
            height: height / h,
        })
    }
}

fn viewport_png(png: Vec<u8>, viewport: [f64; 2], marks: Vec<Rectangle>) -> Result<Capture, Value> {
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
        || !proportional(viewport, dimensions.map(f64::from))
    {
        return Err(invalid());
    }
    Ok(Capture {
        png,
        dimensions,
        marks,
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

#[derive(Deserialize)]
struct Prepared {
    context: CaptureContext,
    mark: Option<Measurement>,
}

pub(in crate::features) async fn capture_before_action(
    surface: &Entity<WebSurface>,
    target: Option<Target>,
    check: impl Fn(&mut AsyncWindowContext) -> Result<Placement, Value>,
    cx: &mut AsyncWindowContext,
) -> Result<(Placement, Option<(Capture, CaptureContext)>), Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let placement = check(cx)?;
    let target = target.map(|target| target.to_json());
    let before: Prepared =
        measure(surface, "capturePrepare", json!([target]), deadline, cx).await?;
    let now = check(cx)?;
    if now != placement {
        return Ok((now, None));
    }
    let png = native_png(surface, "capture_step", deadline, cx).await;
    let now = check(cx)?;
    if now != placement {
        return Ok((now, None));
    }
    let [width, height, ..] = before.context.viewport;
    let marks = before.mark.and_then(|mark| mark.mark(placement).ok());
    let capture = cx
        .background_executor()
        .spawn(async move { viewport_png(png?, [width, height], marks.into_iter().collect()) })
        .await;
    let after: Result<CaptureContext, _> =
        measure(surface, "captureRecheck", json!([]), deadline, cx).await;
    let now = check(cx)?;
    let evidence = if now == placement && after.as_ref() == Ok(&before.context) {
        Some((capture?, before.context))
    } else {
        None
    };
    Ok((now, evidence))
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
    let before: Measurement = measure(
        surface,
        "manualPrepare",
        json!([id, target.to_json()]),
        deadline,
        cx,
    )
    .await?;
    still_placed(cx)?;
    let mark = before.mark(placement)?;
    let png = native_png(surface, "record_step", deadline, cx).await?;
    still_placed(cx)?;
    // Finish decoding before the final page check, so document drift while
    // decoding cannot pass it. The PNG never goes through a file.
    let viewport = before.viewport;
    let capture = cx
        .background_executor()
        .spawn(async move { viewport_png(png, viewport, vec![mark]) })
        .await?;
    still_placed(cx)?;
    let after = measure(surface, "manualRecheck", json!([id]), deadline, cx).await?;
    still_placed(cx)?;
    if before != after {
        return Err(changed());
    }
    Ok((placement, capture))
}

async fn native_png(
    surface: &Entity<WebSurface>,
    op: &str,
    deadline: Instant,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<u8>, Value> {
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
