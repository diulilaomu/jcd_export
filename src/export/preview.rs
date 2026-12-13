//! Geometry previews use the stored coordinates. No external files are loaded.
use super::{invalid, mesh::checked_mesh, xyz};
use crate::model::{JcdDocument, JcdObject};
use geometry::{LineKind, Sink};
use std::io;

mod camera;
mod geometry;
mod raster;

/// Dimensions apply to the complete output sheet, including its dividers.
#[derive(Clone, Copy, Debug)]
pub struct PreviewOptions {
    /// 128 to 4096 pixels.
    pub width: u16,
    /// 128 to 4096 pixels.
    pub height: u16,
    /// 1 (isometric), 2 (front, isometric) or 4 (front, right, top, isometric).
    pub views: u8,
    /// JPEG quality in 1..=100. Ignored when rendering raw RGB.
    pub quality: u8,
    /// Show stored mesh edges instead of shaded faces.
    pub wireframe: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 1024,
            views: 1,
            quality: 95,
            wireframe: false,
        }
    }
}

/// Counts describe the source scene once, regardless of the number of views.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PreviewReport {
    pub segments: usize,
    pub triangles: usize,
    /// Faces shown as outlines because filling them would require more geometry processing.
    pub outline_fallbacks: usize,
    pub unresolved_references: usize,
}

/// Render packed, top-down RGB8. Hidden geometry and Boolean inputs may be included.
pub fn render_rgb(
    doc: &JcdDocument,
    options: &PreviewOptions,
) -> io::Result<(Vec<u8>, PreviewReport)> {
    if !(128..=4096).contains(&options.width) || !(128..=4096).contains(&options.height) {
        return Err(invalid("each preview dimension must be in 128..=4096"));
    }
    if !matches!(options.views, 1 | 2 | 4) {
        return Err(invalid("choose 1, 2 or 4 views"));
    }
    let mut scene = Scene {
        wireframe: options.wireframe,
        ..Default::default()
    };
    let unresolved_references = geometry::walk(doc, &mut scene)?;
    if scene.lines.is_empty() && scene.triangles.is_empty() {
        return Err(invalid(format!(
            "no drawable geometry ({unresolved_references} unresolved references)"
        )));
    }
    let report = PreviewReport {
        unresolved_references,
        segments: scene.lines.len(),
        triangles: scene.triangles.len(),
        outline_fallbacks: scene.outline_fallbacks,
    };
    Ok((raster::render(&scene, options)?, report))
}

/// Encode a complete, top-down RGB8 buffer with 4:4:4 chroma sampling.
#[cfg(feature = "jpeg")]
pub fn encode_jpg(
    rgb: &[u8],
    out: impl io::Write,
    width: u16,
    height: u16,
    quality: u8,
) -> io::Result<()> {
    use jpeg_encoder::{ColorType, Encoder, EncodingError, SamplingFactor};
    if !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || rgb.len() != usize::from(width) * usize::from(height) * 3
    {
        return Err(invalid("expected packed RGB and dimensions in 1..=4096"));
    }
    if !(1..=100).contains(&quality) {
        return Err(invalid("JPEG quality must be in 1..=100"));
    }
    let mut encoder = Encoder::new(out, quality);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    encoder
        .encode(rgb, width, height, ColorType::Rgb)
        .map_err(|err| match err {
            EncodingError::IoError(e) => e,
            other => io::Error::other(other),
        })
}

/// Render and encode a JPEG preview. Discard partial output on I/O error.
#[cfg(feature = "jpeg")]
pub fn write_jpg(
    doc: &JcdDocument,
    out: impl io::Write,
    options: &PreviewOptions,
) -> io::Result<PreviewReport> {
    if !(1..=100).contains(&options.quality) {
        return Err(invalid("JPEG quality must be in 1..=100"));
    }
    let (rgb, report) = render_rgb(doc, options)?;
    encode_jpg(&rgb, out, options.width, options.height, options.quality)?;
    Ok(report)
}

type Point = [f32; 3];
type Color = [u8; 3];

#[derive(Default)]
struct Scene {
    lines: Vec<([Point; 2], Color)>,
    triangles: Vec<([Point; 3], Color)>,
    wireframe: bool,
    outline_fallbacks: usize,
}

impl Scene {
    fn check_capacity(&self, extra: usize) -> io::Result<()> {
        if extra > 2_000_000 - (self.lines.len() + self.triangles.len()) {
            return Err(invalid("preview exceeds two million drawing primitives"));
        }
        Ok(())
    }
}

impl Sink for Scene {
    fn line(&mut self, a: Point, b: Point, kind: LineKind) -> io::Result<()> {
        self.check_capacity(1)?;
        let color = match kind {
            LineKind::Curve => [255, 203, 107],
            LineKind::Surface => [113, 203, 237],
            LineKind::Block => [132, 226, 184],
        };
        self.lines.push(([a, b], color));
        Ok(())
    }

    fn mesh(&mut self, id: usize, object: &JcdObject) -> io::Result<()> {
        let Some(mesh) = checked_mesh(id, object)? else {
            return Ok(());
        };
        // Layer colors distinguish objects without interpreting material names.
        let palette = [
            [237, 177, 84],
            [65, 156, 241],
            [194, 210, 228],
            [231, 135, 104],
            [71, 197, 161],
        ];
        let color = palette[object
            .base()
            .loaded_layer()
            .rem_euclid(palette.len() as i32) as usize];
        let point = |index: u32| xyz(&mesh.points[index as usize]);
        for face in mesh.faces() {
            if self.wireframe || !can_fill(face, point) {
                if !self.wireframe {
                    self.outline_fallbacks += 1;
                }
                self.check_capacity(face.len())?;
                let mut prev = point(face[face.len() - 1]);
                for &index in face {
                    let next = point(index);
                    self.lines.push(([prev, next], color));
                    prev = next;
                }
            } else {
                self.check_capacity(face.len() - 2)?;
                let anchor = point(face[0]);
                for pair in face[1..].windows(2) {
                    let mut triangle = [anchor, point(pair[0]), point(pair[1])];
                    if mesh.reversed {
                        triangle.swap(1, 2);
                    }
                    self.triangles.push((triangle, color));
                }
            }
        }
        Ok(())
    }
}

type V3 = [f64; 3];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross([x, y, z]: V3, [u, v, w]: V3) -> V3 {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Only fan-fill small, strictly convex, planar polygons. Testing every vertex
// against each directed edge also excludes star polygons. Bound quadratic work.
fn can_fill(face: &[u32], point: impl Fn(u32) -> Point) -> bool {
    if face.len() > 32 {
        return false;
    }
    let p = |i: usize| point(face[i]).map(f64::from);
    let origin = p(0);
    let normal = cross(sub(p(1), origin), sub(p(2), origin));
    let norm2 = dot(normal, normal);
    if norm2 == 0.0 {
        return false;
    }
    if face.len() == 3 {
        return true;
    }
    for i in 3..face.len() {
        let d = sub(p(i), origin);
        if dot(d, normal).powi(2) > 1e-10 * norm2 * dot(d, d) {
            return false;
        }
    }
    for i in 0..face.len() {
        let j = (i + 1) % face.len();
        let start = p(i);
        let edge = sub(p(j), start);
        for k in 0..face.len() {
            if k != i && k != j && dot(cross(edge, sub(p(k), start)), normal) <= 0.0 {
                return false;
            }
        }
    }
    true
}
