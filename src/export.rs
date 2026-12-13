//! Iterate stored objects in file order. No visibility filtering, placement,
//! reference expansion, surface evaluation or Boolean operations are performed.

use crate::model::{JcdDocument, JcdObject, Point};
use std::io::{self, Write};

mod mesh;
mod preview;
pub use mesh::{write_obj, write_stl};
pub use preview::{PreviewOptions, PreviewReport, render_rgb};
#[cfg(feature = "jpeg")]
pub use preview::{encode_jpg, write_jpg};

/// Visit each record in preorder. IDs start at one. Zero denotes the document.
fn visit<'a>(
    doc: &'a JcdDocument,
    mut emit: impl FnMut(usize, usize, &'a JcdObject) -> io::Result<()>,
) -> io::Result<()> {
    fn walk<'a>(
        object: &'a JcdObject,
        parent: usize,
        count: &mut usize,
        emit: &mut impl FnMut(usize, usize, &'a JcdObject) -> io::Result<()>,
    ) -> io::Result<()> {
        *count += 1;
        let id = *count;
        emit(id, parent, object)?;
        if let JcdObject::Group { children, .. } = object {
            for child in children {
                walk(child, id, count, emit)?;
            }
        }
        Ok(())
    }
    let mut count = 0;
    if let JcdDocument::Model { objects, .. } = doc {
        for item in objects {
            walk(&item.object, 0, &mut count, &mut emit)?;
        }
    }
    Ok(())
}

/// One numeric CSV row per object. Material keys and paths are omitted.
pub fn write_inventory(doc: &JcdDocument, mut out: impl Write) -> io::Result<()> {
    writeln!(out, "id,parent,type,layer,points,polygons")?;
    visit(doc, |id, parent, object| {
        let (points, polygons) = match object {
            JcdObject::Curve { pab, .. } | JcdObject::Surface { pab, .. } => (pab.points.len(), 0),
            JcdObject::FacetMesh {
                pab, polygon_sizes, ..
            } => (pab.points.len(), polygon_sizes.len()),
            JcdObject::Block { points, .. } => (points.len(), 0),
            _ => (0, 0),
        };
        let kind = object.type_id();
        let layer = object.base().loaded_layer();
        writeln!(out, "{id},{parent},{kind},{layer},{points},{polygons}")
    })
}

fn xyz(p: &Point) -> [f32; 3] {
    [p.x, p.y, p.z]
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Stored points of types 2, 3, 4 and 5. Control points are not tessellated.
/// Point indices are zero-based within an object. Type 5 has no point flags.
pub fn write_points(doc: &JcdDocument, mut out: impl Write) -> io::Result<()> {
    writeln!(out, "id,type,index,x,y,z,flag")?;
    visit(doc, |id, _, object| {
        let kind = object.type_id();
        let mut row = |index: usize, [x, y, z]: [f32; 3], flag: Option<u32>| -> io::Result<()> {
            if ![x, y, z].into_iter().all(f32::is_finite) {
                return Err(invalid(format!(
                    "object {id}, point {index}: non-finite coordinate"
                )));
            }
            write!(out, "{id},{kind},{index},{x},{y},{z},")?;
            if let Some(f) = flag {
                write!(out, "{f}")?;
            }
            writeln!(out)
        };
        match object {
            JcdObject::Curve { pab, .. }
            | JcdObject::Surface { pab, .. }
            | JcdObject::FacetMesh { pab, .. } => {
                for (i, p) in pab.points.iter().enumerate() {
                    row(i, xyz(p), Some(p.flag))?;
                }
            }
            JcdObject::Block { points, .. } => {
                for (i, p) in points.iter().enumerate() {
                    row(i, *p, None)?;
                }
            }
            _ => {}
        }
        Ok(())
    })
}
