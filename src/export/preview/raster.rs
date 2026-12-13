//! Bounded software rasterizer. Each view has its own depth buffer and camera.
use super::camera::{Camera, View};
use super::{Color, PreviewOptions, Scene, V3, cross, dot, invalid, sub};
use std::io;

pub(super) fn render(scene: &Scene, options: &PreviewOptions) -> io::Result<Vec<u8>> {
    let (width, height) = (usize::from(options.width), usize::from(options.height));
    let mut rgb = vec![0; width * height * 3];
    let views: &[View] = match options.views {
        1 => &[View::Iso],
        2 => &[View::Front, View::Iso],
        4 => &[View::Front, View::Right, View::Top, View::Iso],
        _ => unreachable!("checked in render_rgb"),
    };
    let cols = views.len().min(2);
    let rows = views.len() / cols;
    let mut budget = Budget(360_000_000);
    for (i, &view) in views.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        let (x, y) = (col * width / cols, row * height / rows);
        let w = (col + 1) * width / cols - x;
        let h = (row + 1) * height / rows - y;
        // Supersample small views, limiting scratch space for large sheets.
        let ss = if w * h <= 1_500_000 { 2 } else { 1 };
        let mut tile = Tile::new(w * ss, h * ss, ss);
        let label = views.len() > 1 && w >= 144 && h >= 112;
        let footer = if label { 16 * ss } else { 0 };
        let camera = Camera::fit(view, scene, tile.w, tile.h, footer);
        for &(tri, color) in &scene.triangles {
            tile.triangle(tri.map(|p| camera.screen(p)), color, &mut budget)?;
        }
        for &(line, color) in &scene.lines {
            tile.line(line.map(|p| camera.screen(p)), color, &mut budget)?;
        }
        if label {
            tile.label(view.label());
        }
        for r in 0..h {
            for c in 0..w {
                let pixel = if (col > 0 && c == 0) || (row > 0 && r == 0) {
                    [66, 82, 99]
                } else {
                    tile.resolve(c, r)
                };
                let dst = ((y + r) * width + x + c) * 3;
                rgb[dst..dst + 3].copy_from_slice(&pixel);
            }
        }
    }
    Ok(rgb)
}

// Overlapping full-screen faces can otherwise multiply work far beyond the
// input and output sizes. Count bounding-box samples and line steps per sheet.
struct Budget(u64);
impl Budget {
    fn charge(&mut self, n: usize) -> io::Result<()> {
        self.0 = self
            .0
            .checked_sub(n as u64)
            .ok_or_else(|| invalid("preview too complex; reduce size or view count"))?;
        Ok(())
    }
}

struct Tile {
    w: usize,
    h: usize,
    ss: usize,
    rgb: Vec<Color>,
    depth: Vec<f32>,
}

impl Tile {
    fn new(w: usize, h: usize, ss: usize) -> Self {
        let mut rgb = vec![[0; 3]; w * h];
        for (i, row) in rgb.chunks_exact_mut(w).enumerate() {
            let t = (11 * (h - i) / h) as u8;
            row.fill([12 + t, 19 + t, 29 + t]);
        }
        Self {
            w,
            h,
            ss,
            rgb,
            depth: vec![f32::NEG_INFINITY; w * h],
        }
    }

    fn resolve(&self, x: usize, y: usize) -> Color {
        let k = (y * self.w + x) * self.ss;
        if self.ss == 1 {
            return self.rgb[k];
        }
        let samples = [k, k + 1, k + self.w, k + self.w + 1];
        std::array::from_fn(|c| {
            ((samples
                .iter()
                .map(|&j| u16::from(self.rgb[j][c]))
                .sum::<u16>()
                + 2)
                / 4) as u8
        })
    }

    fn paint(&mut self, x: usize, y: usize, z: f64, color: Color) {
        let k = y * self.w + x;
        if z as f32 >= self.depth[k] {
            self.rgb[k] = color;
            self.depth[k] = z as f32;
        }
    }

    fn line(&mut self, [a, b]: [V3; 2], color: Color, budget: &mut Budget) -> io::Result<()> {
        let d = sub(b, a);
        let steps = d[0].abs().max(d[1].abs()).ceil() as usize;
        // Subpixel segments and single control points remain visible.
        let radius = if a == b { self.ss * 2 } else { self.ss / 2 };
        budget.charge((steps + 1) * (2 * radius + 1).pow(2))?;
        for i in 0..=steps {
            let t = if steps == 0 {
                f64::from(b[2] > a[2])
            } else {
                i as f64 / steps as f64
            };
            let x = (a[0] + t * d[0]).round() as usize;
            let y = (a[1] + t * d[1]).round() as usize;
            let z = a[2] + t * d[2];
            for r in y.saturating_sub(radius)..=(y + radius).min(self.h - 1) {
                for c in x.saturating_sub(radius)..=(x + radius).min(self.w - 1) {
                    if steps != 0 || c.abs_diff(x).pow(2) + r.abs_diff(y).pow(2) <= radius * radius
                    {
                        self.paint(c, r, z, color);
                    }
                }
            }
        }
        Ok(())
    }

    fn triangle(&mut self, [a, b, c]: [V3; 3], base: Color, budget: &mut Budget) -> io::Result<()> {
        let ab = sub(b, a);
        let ac = sub(c, a);
        let n = cross(ab, ac);
        let area = n[2];
        if area.abs() < 1e-8 {
            // Orthographic side views can turn a whole surface into a line.
            self.line([a, b], base, budget)?;
            self.line([b, c], base, budget)?;
            return self.line([c, a], base, budget);
        }
        let range = |axis: usize, limit: usize| {
            let lo = a[axis].min(b[axis]).min(c[axis]).floor() as usize;
            let hi = a[axis].max(b[axis]).max(c[axis]).ceil() as usize;
            lo.min(limit)..(hi + 1).min(limit)
        };
        let xs = range(0, self.w);
        let ys = range(1, self.h);
        budget.charge(xs.len() * ys.len())?;
        let color = shade(base, n);
        for y in ys {
            let dy = y as f64 - a[1];
            for x in xs.clone() {
                let dx = x as f64 - a[0];
                let u = (dx * ac[1] - dy * ac[0]) / area;
                let v = (ab[0] * dy - ab[1] * dx) / area;
                if u >= -1e-9 && v >= -1e-9 && u + v <= 1.000000001 {
                    self.paint(x, y, a[2] + u * ab[2] + v * ac[2], color);
                }
            }
        }
        Ok(())
    }

    // Tiny 5x7 view labels keep the sheet independent of platform fonts.
    fn label(&mut self, text: &str) {
        let unit = self.ss
            * if self.w.min(self.h) / self.ss >= 320 {
                2
            } else {
                1
            };
        for (i, c) in text.bytes().enumerate() {
            let rows = match c {
                b'F' => [31, 16, 16, 30, 16, 16, 16],
                b'R' => [30, 17, 17, 30, 20, 18, 17],
                b'O' => [14, 17, 17, 17, 17, 17, 14],
                b'N' => [17, 25, 25, 21, 19, 19, 17],
                b'T' => [31, 4, 4, 4, 4, 4, 4],
                b'I' => [14, 4, 4, 4, 4, 4, 14],
                b'G' => [14, 17, 16, 23, 17, 17, 14],
                b'H' => [17, 17, 17, 31, 17, 17, 17],
                b'P' => [30, 17, 17, 30, 16, 16, 16],
                b'S' => [15, 16, 16, 14, 1, 1, 30],
                _ => continue,
            };
            for (r, row) in rows.into_iter().enumerate() {
                for col in 0..5 {
                    if row & (16 >> col) == 0 {
                        continue;
                    }
                    let x = 14 * self.ss + (7 * i + col) * unit;
                    let y = self.h - 12 * self.ss - (7 - r) * unit;
                    for dy in 0..unit {
                        let pos = (y + dy) * self.w + x;
                        self.rgb[pos..pos + unit].fill([164, 188, 210]);
                    }
                }
            }
        }
    }
}

/// Two-sided flat lighting with a broad key, a side fill and a narrow highlight.
fn shade(base: Color, normal: V3) -> Color {
    let scale = normal[2].signum() / dot(normal, normal).sqrt();
    let n = normal.map(|c| c * scale);
    let key = dot(n, [-0.49, -0.71, 0.50]).max(0.);
    let fill = dot(n, [0.84, 0.05, 0.54]).max(0.);
    let edge = (1. - n[2]).powi(3);
    let gloss = dot(n, [-0.29, -0.39, 0.874]).max(0.).powi(30)
        + 0.65 * dot(n, [0.78, 0.57, 0.25]).max(0.).powi(24);
    base.map(|c| {
        (f64::from(c) * (0.34 + 0.66 * key + 0.31 * fill + 0.35 * edge) + 145. * gloss).round()
            as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_hides_farther_faces_and_edges_in_either_order() {
        let mut budget = Budget(10_000);
        let mut tile = Tile::new(24, 24, 1);
        let tri = |z| [[1., 1., z], [20., 1., z], [1., 20., z]];
        tile.triangle(tri(10.), [210, 110, 80], &mut budget)
            .unwrap();
        let near = tile.resolve(6, 6);
        assert!(near[0] > near[2]);
        tile.triangle(tri(1.), [12, 20, 230], &mut budget).unwrap();
        tile.line([[1., 6., 2.], [20., 6., 2.]], [255; 3], &mut budget)
            .unwrap();
        assert_eq!(tile.resolve(6, 6), near);
        tile.line([[1., 6., 12.], [20., 6., 12.]], [255; 3], &mut budget)
            .unwrap();
        assert_eq!(tile.resolve(6, 6), [255; 3]);
        tile.triangle(tri(22.), [12, 20, 230], &mut budget).unwrap();
        let blue = tile.resolve(6, 6);
        assert!(blue[2] > blue[0]);
    }

    #[test]
    fn work_limit_rejects_overdraw_before_rasterizing() {
        let mut tile = Tile::new(128, 128, 1);
        let mut budget = Budget(100);
        let before = tile.rgb.clone();
        let result = tile.triangle(
            [[0., 0., 0.], [100., 0., 0.], [0., 100., 0.]],
            [255; 3],
            &mut budget,
        );
        assert!(result.is_err());
        assert!(before == tile.rgb);
    }
}
