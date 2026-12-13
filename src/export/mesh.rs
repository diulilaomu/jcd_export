use super::{invalid, visit, xyz};
use crate::model::{FACET_REVERSED, JcdDocument, JcdObject, Point};
use std::io::{self, Write};

pub(super) struct Mesh<'a> {
    id: usize,
    pub(super) points: &'a [Point],
    sizes: &'a [i32],
    indices: &'a [u32],
    pub(super) reversed: bool,
}

impl Mesh<'_> {
    // Each range and index is checked in checked_mesh(), before slicing.
    pub(super) fn faces(&self) -> impl Iterator<Item = &[u32]> {
        let mut remaining = self.indices;
        self.sizes.iter().map(move |&n| {
            let (face, tail) = remaining.split_at(n as usize);
            remaining = tail;
            face
        })
    }
}

pub(super) fn checked_mesh(id: usize, object: &JcdObject) -> io::Result<Option<Mesh<'_>>> {
    let JcdObject::FacetMesh {
        pab,
        polygon_sizes,
        vertex_indices,
    } = object
    else {
        return Ok(None);
    };
    let mut count = 0usize;
    for &size in polygon_sizes {
        if size < 3 {
            return Err(invalid(format!("object {id}: polygon has {size} vertices")));
        }
        count = count
            .checked_add(size as usize)
            .ok_or_else(|| invalid("polygon size overflow"))?;
    }
    if count != vertex_indices.len() {
        return Err(invalid(format!(
            "object {id}: inconsistent polygon index count"
        )));
    }
    if count == 0 {
        return Ok(None);
    }
    if let Some(i) = vertex_indices
        .iter()
        .find(|&&i| i as usize >= pab.points.len())
    {
        return Err(invalid(format!(
            "object {id}: vertex index {i} out of range"
        )));
    }
    if pab
        .points
        .iter()
        .any(|p| !xyz(p).into_iter().all(f32::is_finite))
    {
        return Err(invalid(format!("object {id}: non-finite vertex")));
    }
    Ok(Some(Mesh {
        id,
        points: &pab.points,
        sizes: polygon_sizes,
        indices: vertex_indices,
        reversed: pab.base.packed_flags & FACET_REVERSED != 0,
    }))
}

fn meshes(doc: &JcdDocument) -> io::Result<Vec<Mesh<'_>>> {
    let mut result = Vec::new();
    visit(doc, |id, _, object| {
        if let Some(mesh) = checked_mesh(id, object)? {
            result.push(mesh);
        }
        Ok(())
    })?;
    if result.is_empty() {
        return Err(invalid("no stored type 4 polygons; try the points export"));
    }
    Ok(result)
}

/// Write Wavefront OBJ polygons. Object IDs match the inventory.
/// The first vertex stays fixed when reversing a face.
pub fn write_obj(doc: &JcdDocument, mut out: impl Write) -> io::Result<()> {
    let mut first = 1u64;
    for mesh in meshes(doc)? {
        writeln!(out, "o mesh_{}", mesh.id)?;
        for p in mesh.points {
            writeln!(out, "v {} {} {}", p.x, p.y, p.z)?;
        }
        for face in mesh.faces() {
            write!(out, "f {}", first + u64::from(face[0]))?;
            for i in 1..face.len() {
                let index = if mesh.reversed { face.len() - i } else { i };
                write!(out, " {}", first + u64::from(face[index]))?;
            }
            writeln!(out)?;
        }
        first += mesh.points.len() as u64;
    }
    Ok(())
}

// Calculate the triangle normal with wider intermediates than the stored f32s.
fn facet_normal(vertices: [[f32; 3]; 3]) -> Option<[f32; 3]> {
    let [a, b, c] = vertices.map(|v| v.map(f64::from));
    let [x, y, z] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let [u, v, w] = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let normal = [y * w - z * v, z * u - x * w, x * v - y * u];
    let length = normal[0].hypot(normal[1]).hypot(normal[2]);
    (length > 0.0).then(|| normal.map(|value| (value / length) as f32))
}

fn write_facet_binary(
    out: &mut impl Write,
    normal: [f32; 3],
    vertices: [[f32; 3]; 3],
) -> io::Result<()> {
    for component in normal {
        out.write_all(&component.to_le_bytes())?;
    }
    for vertex in vertices {
        for component in vertex {
            out.write_all(&component.to_le_bytes())?;
        }
    }
    out.write_all(&0u16.to_le_bytes())
}

/// Binary STL for stored triangle meshes. Reject the entire export if any
/// polygon needs triangulation or a triangle has zero area. Discard output on error.
pub fn write_stl(doc: &JcdDocument, mut out: impl Write) -> io::Result<()> {
    let meshes = meshes(doc)?;
    let mut count = 0u32;
    for mesh in &meshes {
        if mesh.sizes.iter().any(|&n| n != 3) {
            return Err(invalid(format!(
                "object {}: non-triangular polygon; use OBJ",
                mesh.id
            )));
        }
        count = u32::try_from(mesh.sizes.len())
            .ok()
            .and_then(|n| count.checked_add(n))
            .ok_or_else(|| invalid("STL triangle count exceeds u32"))?;
    }
    let mut header = [0u8; 80];
    let label = b"jcd-export / stored triangles only";
    header[..label.len()].copy_from_slice(label);
    out.write_all(&header)?;
    out.write_all(&count.to_le_bytes())?;
    for mesh in meshes {
        for (i, face) in mesh.faces().enumerate() {
            let mut vertices = [face[0], face[1], face[2]].map(|j| xyz(&mesh.points[j as usize]));
            if mesh.reversed {
                vertices.swap(1, 2);
            }
            let normal = facet_normal(vertices).ok_or_else(|| {
                invalid(format!("object {}, face {i}: degenerate triangle", mesh.id))
            })?;
            write_facet_binary(&mut out, normal, vertices)?;
        }
    }
    Ok(())
}
