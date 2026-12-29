use super::Sprite;
use crate::office::Rgb;

pub(super) type Point = (f64, f64);

pub(super) const fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub(super) fn mix(Rgb(r, g, b): Rgb, Rgb(s, t, u): Rgb, amount: f64) -> Rgb {
    let channel =
        |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount).round() as u8;
    Rgb(channel(r, s), channel(g, t), channel(b, u))
}

pub(super) fn dk(color: Rgb, amount: f64) -> Rgb {
    mix(color, rgb(0x1c1038), amount)
}

pub(super) fn lt(color: Rgb, amount: f64) -> Rgb {
    mix(color, rgb(0xfff4d6), amount)
}

pub(super) const fn rgba(Rgb(r, g, b): Rgb) -> [u8; 4] {
    [r, g, b, 255]
}

impl Sprite {
    pub(super) fn blank(width: u32, height: u32, anchor: (i32, i32)) -> Self {
        Self {
            width,
            height,
            anchor,
            rgba: vec![0; width as usize * height as usize * 4],
        }
    }

    pub(super) fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..y + height {
            let start = (row as usize * self.width as usize + x as usize) * 4;
            rgba.extend_from_slice(&self.rgba[start..start + width as usize * 4]);
        }
        Self {
            width,
            height,
            anchor: (self.anchor.0 - x as i32, self.anchor.1 - y as i32),
            rgba,
        }
    }

    pub(super) fn trim(self) -> Self {
        let (mut left, mut top, mut right, mut bottom) = (self.width, self.height, 0, 0);
        for (i, pixel) in self.rgba.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] != 0 {
                let x = i as u32 % self.width;
                let y = i as u32 / self.width;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
        if left <= right && top <= bottom {
            self.crop(left, top, right - left + 1, bottom - top + 1)
        } else {
            self
        }
    }

    pub(super) fn pixel_mut(&mut self, x: i32, y: i32) -> &mut [u8] {
        let start = (y as usize * self.width as usize + x as usize) * 4;
        &mut self.rgba[start..start + 4]
    }

    pub(super) fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        self.paint_rect(x, y, w, h, rgba(color));
    }

    pub(super) fn paint_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: [u8; 4]) {
        let left = x.max(0);
        let right = (x + w).min(self.width as i32);
        if left >= right {
            return;
        }
        let stride = self.width as usize * 4;
        for y in y.max(0)..(y + h).min(self.height as i32) {
            let start = y as usize * stride;
            let row = &mut self.rgba[start + left as usize * 4..start + right as usize * 4];
            for pixel in row.as_chunks_mut::<4>().0 {
                if color[3] == 255 || pixel[3] == 0 {
                    pixel.copy_from_slice(&color);
                } else {
                    // Source-over in straight alpha; divide the colour by the new alpha.
                    let src = u32::from(color[3]) * 255;
                    let dst = u32::from(pixel[3]) * (255 - u32::from(color[3]));
                    let alpha = src + dst;
                    for channel in 0..3 {
                        let value =
                            u32::from(color[channel]) * src + u32::from(pixel[channel]) * dst;
                        pixel[channel] = ((value + alpha / 2) / alpha) as u8;
                    }
                    pixel[3] = ((alpha + 127) / 255) as u8;
                }
            }
        }
    }

    pub(super) fn polygon(&mut self, points: &[Point], color: [u8; 4]) {
        let y_min = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let y_max = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        let pixel_edge = |n: f64| (n - 0.5).ceil() as i32;
        let mut intersections = Vec::with_capacity(points.len());
        for y in pixel_edge(y_min)..pixel_edge(y_max) {
            let center = f64::from(y) + 0.5;
            intersections.clear();
            for (&(ax, ay), &(bx, by)) in points.iter().zip(points.iter().cycle().skip(1)) {
                if (ay <= center) != (by <= center) {
                    intersections.push(ax + (center - ay) / (by - ay) * (bx - ax));
                }
            }
            intersections.sort_by(f64::total_cmp);
            for &[left, right] in intersections.as_chunks::<2>().0 {
                let left = pixel_edge(left);
                let right = pixel_edge(right);
                self.paint_rect(left, y, right - left, 1, color);
            }
        }
    }

    pub(super) fn line(&mut self, (ax, ay): Point, (bx, by): Point, color: Rgb) {
        let (dx, dy) = (bx - ax, by - ay);
        let steps = dx.abs().max(dy.abs()).max(1.0);
        for step in 0..=steps as u32 {
            let step = f64::from(step);
            let x = (ax + dx * step / steps).floor() as i32;
            let y = (ay + dy * step / steps).floor() as i32;
            self.rect(x, y, 1, 1, color);
        }
    }
}

pub(super) struct Iso(pub Sprite);

#[derive(Default)]
pub(super) struct BoxStyle {
    pub left: Option<Rgb>,
    pub top: Option<Rgb>,
    pub plain: bool,
}

impl Iso {
    pub fn point(&self, x: f64, y: f64, z: f64) -> Point {
        let (ox, oy) = self.0.anchor;
        (
            f64::from(ox) + (x - y) * 16.0,
            f64::from(oy) + (x + y) * 8.0 - z,
        )
    }

    /// Draw something with its own origin at a tile of this drawing.
    pub fn at(&mut self, (x, y): Point, draw: impl FnOnce(&mut Self)) {
        let anchor = self.0.anchor;
        let (px, py) = self.point(x, y, 0.0);
        self.0.anchor = (px.round() as i32, py.round() as i32);
        draw(self);
        self.0.anchor = anchor;
    }

    pub fn flat(&mut self, (x, y): Point, (w, d): Point, z: f64, color: Rgb) {
        let corners = [
            self.point(x, y, z),
            self.point(x + w, y, z),
            self.point(x + w, y + d, z),
            self.point(x, y + d, z),
        ];
        self.0.polygon(&corners, rgba(color));
    }

    pub fn left(&mut self, (a, b): Point, y: f64, (low, high): Point, color: Rgb) {
        let corners = [
            self.point(a, y, high),
            self.point(b, y, high),
            self.point(b, y, low),
            self.point(a, y, low),
        ];
        self.0.polygon(&corners, rgba(color));
    }

    pub fn right(&mut self, (a, b): Point, x: f64, (low, high): Point, color: Rgb) {
        let corners = [
            self.point(x, b, high),
            self.point(x, a, high),
            self.point(x, a, low),
            self.point(x, b, low),
        ];
        self.0.polygon(&corners, rgba(color));
    }

    pub fn cuboid(&mut self, origin: (f64, f64, f64), size: (f64, f64, f64), color: Rgb) {
        self.styled_box(origin, size, color, BoxStyle::default());
    }

    pub fn plain_box(&mut self, origin: (f64, f64, f64), size: (f64, f64, f64), color: Rgb) {
        self.styled_box(
            origin,
            size,
            color,
            BoxStyle {
                plain: true,
                ..BoxStyle::default()
            },
        );
    }

    pub fn styled_box(
        &mut self,
        (x, y, z): (f64, f64, f64),
        (w, d, h): (f64, f64, f64),
        color: Rgb,
        style: BoxStyle,
    ) {
        self.left(
            (x, x + w),
            y + d,
            (z, z + h),
            style.left.unwrap_or_else(|| dk(color, 0.16)),
        );
        self.right((y, y + d), x + w, (z, z + h), dk(color, 0.36));
        let top = style.top.unwrap_or(color);
        self.flat((x, y), (w, d), z + h, top);
        if !style.plain && (w > 0.3 || d > 0.3) {
            let a = self.point(x, y + d, z + h);
            let b = self.point(x + w, y + d, z + h);
            let c = self.point(x + w, y, z + h);
            let edge = lt(top, 0.35);
            self.0.line(a, b, edge);
            self.0.line(b, c, edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_fills_whole_pixels_by_their_centres() {
        let mut sprite = Sprite::blank(4, 4, (0, 0));
        let ink = [33, 74, 123, 255];
        sprite.polygon(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], ink);
        let expected = [
            [true, true, true, false],
            [true, true, false, false],
            [true, false, false, false],
            [false, false, false, false],
        ];
        let pixels = sprite.rgba.as_chunks::<4>().0;
        for (pixel, filled) in pixels.iter().zip(expected.into_iter().flatten()) {
            assert_eq!(*pixel, if filled { ink } else { [0; 4] });
        }
    }
}
