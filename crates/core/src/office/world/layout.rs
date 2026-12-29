use super::{Camera, OFFICE_SIZE, SIGN_HEIGHT};
use crate::office::art::ANNEX_SIZE;

pub(super) type Tile = (f32, f32);
/// The annexes' back corners: in front of the office, and to its right.
pub(super) const ANNEXES: [Tile; 2] = [(0., 7.), (8., 3.)];
const HALF_WIDTH: f32 = 16.;
const HALF_HEIGHT: f32 = 8.;

pub(super) fn project((x, y): Tile, z: f32) -> (i32, i32) {
    (
        ((x - y) * HALF_WIDTH + 0.5).floor() as i32,
        ((x + y) * HALF_HEIGHT - z + 0.5).floor() as i32,
    )
}

/// The floor of an office and its annexes: back corners and sizes, in tiles.
fn floors() -> impl Iterator<Item = (Tile, (u32, u32))> {
    let annexes = ANNEXES.into_iter().map(|at| (at, (ANNEX_SIZE, ANNEX_SIZE)));
    std::iter::once(((0., 0.), OFFICE_SIZE)).chain(annexes)
}

/// Leaves three tiles between offices, annexes included, for walls and signs.
pub(super) fn cell(index: usize, cols: usize) -> (i32, i32) {
    let col = (index % cols) as i32;
    let row = (index / cols) as i32;
    let x = ((col + 1) / 2 + row) * 15;
    let y = (row - col / 2) * 14;
    ((x - y) * HALF_WIDTH as i32, (x + y) * HALF_HEIGHT as i32)
}

struct Bounds {
    min: (i32, i32),
    max: (i32, i32),
}

impl Bounds {
    fn rooms(cells: impl Iterator<Item = (i32, i32)>) -> Self {
        let mut cells = cells.peekable();
        if cells.peek().is_none() {
            return Self {
                min: (0, 0),
                max: (0, 0),
            };
        }
        let mut bounds = Self {
            min: (i32::MAX, i32::MAX),
            max: (i32::MIN, i32::MIN),
        };
        for (x, y) in cells {
            // Include the wall trim, sign anchor and the bottom pixel of the slab.
            for ((fx, fy), (w, d)) in floors() {
                let (w, d) = (w as f32, d as f32);
                bounds.min.0 = bounds.min.0.min(x + project((fx, fy + d), 0.).0 - 4);
                bounds.max.0 = bounds.max.0.max(x + project((fx + w, fy), 0.).0 + 4);
                bounds.max.1 = bounds.max.1.max(y + project((fx + w, fy + d), 0.).1 + 10);
            }
            bounds.min.1 = bounds.min.1.min(y - SIGN_HEIGHT);
        }
        bounds
    }

    fn fit(&self, (width, height): (f32, f32)) -> f32 {
        let dx = (self.max.0 - self.min.0).max(1) as f32;
        let dy = (self.max.1 - self.min.1).max(1) as f32;
        (width / dx).min(height / dy)
    }
}

pub(super) fn place(
    count: usize,
    viewport: (f32, f32),
    focus: Option<usize>,
    max_scale: u32,
    pan: &mut (f32, f32),
) -> (usize, Camera) {
    let mut cols = 1;
    let mut bounds = Bounds::rooms((0..count).map(|i| cell(i, cols)));
    let mut fit = bounds.fit(viewport);
    for candidate in 2..=count {
        let next = Bounds::rooms((0..count).map(|i| cell(i, candidate)));
        let zoom = next.fit(viewport);
        if zoom > fit {
            cols = candidate;
            bounds = next;
            fit = zoom;
        }
    }
    if let Some(i) = focus {
        bounds = Bounds::rooms(std::iter::once(cell(i, cols)));
        fit = bounds.fit(viewport);
    }
    let scale = (fit.floor() as u32).clamp(1, max_scale.max(1));
    let centre = |device: f32, low: i32, high: i32| {
        ((device / scale as f32 - low as f32 - high as f32) * 0.5 + 0.5).floor() as i32
    };
    let mut origin = (
        centre(viewport.0, bounds.min.0, bounds.max.0),
        centre(viewport.1, bounds.min.1, bounds.max.1),
    );
    // One office stays centred, and the overview where it was.
    if focus.is_none() {
        let scroll = |centre: i32, device: f32, low: i32, high: i32, pan: &mut f32| {
            let first = (device / scale as f32).floor() as i32 - high;
            let last = -low;
            if first >= last {
                *pan = 0.;
                return centre;
            }
            let at = (centre as f32 + *pan / scale as f32).clamp(first as f32, last as f32);
            *pan = (at - centre as f32) * scale as f32;
            at.round() as i32
        };
        origin = (
            scroll(origin.0, viewport.0, bounds.min.0, bounds.max.0, &mut pan.0),
            scroll(origin.1, viewport.1, bounds.min.1, bounds.max.1, &mut pan.1),
        );
    }
    (cols, Camera { scale, origin })
}

pub(super) fn hit(camera: &Camera, (px, py): (f32, f32), (cx, cy): (i32, i32)) -> bool {
    let u = (px / camera.scale as f32 - camera.origin.0 as f32 - cx as f32) / HALF_WIDTH;
    let v = (py / camera.scale as f32 - camera.origin.1 as f32 - cy as f32) / HALF_HEIGHT;
    let x = (u + v) * 0.5;
    let y = (v - u) * 0.5;
    floors().any(|((fx, fy), (w, d))| {
        (fx - 1.0..=fx + w as f32).contains(&x) && (fy - 1.0..=fy + d as f32).contains(&y)
    })
}
