//! Stream stored control polygons, nets and contours in document order.
use super::super::{invalid, visit, xyz};
use crate::model::{JcdDocument, JcdObject, Point};
use std::io;

#[derive(Copy, Clone, Debug)]
pub(super) enum LineKind {
    Curve,
    Surface,
    Block,
}

pub(super) trait Sink {
    fn line(&mut self, a: [f32; 3], b: [f32; 3], kind: LineKind) -> io::Result<()>;
    fn mesh(&mut self, id: usize, object: &JcdObject) -> io::Result<()>;
}

fn polyline(
    id: usize,
    points: impl ExactSizeIterator<Item = [f32; 3]>,
    closed: bool,
    kind: LineKind,
    sink: &mut impl Sink,
) -> io::Result<()> {
    let count = points.len();
    let mut points = points.map(|point| {
        if point.into_iter().all(f32::is_finite) {
            Ok(point)
        } else {
            Err(invalid(format!("object {id}: non-finite coordinate")))
        }
    });
    let Some(first) = points.next().transpose()? else {
        return Ok(());
    };
    let mut last = first;
    for point in points {
        let point = point?;
        sink.line(last, point, kind)?;
        last = point;
    }
    // A singleton is a dot. Two points already share the only possible edge.
    if count == 1 || (closed && count > 2 && last != first) {
        sink.line(last, first, kind)?;
    }
    Ok(())
}

fn control_net(
    id: usize,
    points: &[Point],
    values: &[u32; 13],
    sink: &mut impl Sink,
) -> io::Result<()> {
    let (rows, cols) = (values[0] as usize, values[1] as usize);
    if rows.checked_mul(cols) != Some(points.len()) {
        return Err(invalid(format!(
            "object {id}: inconsistent surface dimensions"
        )));
    }
    if points.is_empty() {
        return Ok(());
    }
    // U advances by a whole row, V by one point. Draw a 1x1 net just once.
    if cols > 1 || rows == 1 {
        for row in points.chunks_exact(cols) {
            polyline(
                id,
                row.iter().map(xyz),
                values[9] != 0,
                LineKind::Surface,
                sink,
            )?;
        }
    }
    if rows > 1 {
        for col in 0..cols {
            let column = points[col..].iter().step_by(cols).map(xyz);
            polyline(id, column, values[4] != 0, LineKind::Surface, sink)?;
        }
    }
    Ok(())
}

/// Return the number of unexpanded references, including those inside groups.
pub(super) fn walk(doc: &JcdDocument, sink: &mut impl Sink) -> io::Result<usize> {
    let mut references = 0;
    visit(doc, |id, _, object| {
        match object {
            JcdObject::Curve { pab, params, .. } => {
                polyline(
                    id,
                    pab.points.iter().map(xyz),
                    params[2] != 0,
                    LineKind::Curve,
                    sink,
                )?;
            }
            JcdObject::Surface { pab, values, .. } => control_net(id, &pab.points, values, sink)?,
            JcdObject::FacetMesh { .. } => sink.mesh(id, object)?,
            JcdObject::Block {
                values,
                segments,
                points,
                ..
            } => {
                let malformed = || invalid(format!("object {id}: inconsistent block contours"));
                if segments.len() != values[0] as usize {
                    return Err(malformed());
                }
                let mut remaining = points.as_slice();
                for segment in segments {
                    let count = usize::try_from(segment.count).map_err(|_| malformed())?;
                    let (contour, rest) =
                        remaining.split_at_checked(count).ok_or_else(malformed)?;
                    polyline(id, contour.iter().copied(), true, LineKind::Block, sink)?;
                    remaining = rest;
                }
                if !remaining.is_empty() {
                    return Err(malformed());
                }
            }
            JcdObject::IndexedRef { .. } => references += 1,
            JcdObject::Group { .. } | JcdObject::AxisGuide { .. } => {}
        }
        Ok(())
    })?;
    Ok(references)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Edges(Vec<(f32, f32)>);

    impl Sink for Edges {
        fn line(&mut self, a: [f32; 3], b: [f32; 3], _: LineKind) -> io::Result<()> {
            self.0.push((a[0], b[0]));
            Ok(())
        }

        fn mesh(&mut self, _: usize, _: &JcdObject) -> io::Result<()> {
            panic!("unexpected mesh")
        }
    }

    fn point(x: u8) -> Point {
        Point {
            x: x.into(),
            y: 0.0,
            z: 0.0,
            flag: 0,
        }
    }

    #[test]
    fn non_square_net_wraps_only_the_requested_axis() {
        let points: Vec<_> = (0..12).map(point).collect();
        let mut values = [0; 13];
        values[0] = 3;
        values[1] = 4;
        values[4] = 1;
        let mut edges = Edges::default();
        control_net(1, &points, &values, &mut edges).unwrap();
        assert_eq!(edges.0.len(), 3 * 3 + 4 * 3);
        assert!(edges.0.contains(&(8.0, 0.0)));
        assert!(!edges.0.contains(&(3.0, 0.0)));

        values[4] = 0;
        values[9] = 1;
        edges.0.clear();
        control_net(1, &points, &values, &mut edges).unwrap();
        assert_eq!(edges.0.len(), 3 * 4 + 4 * 2);
        assert!(!edges.0.contains(&(8.0, 0.0)));
        assert!(edges.0.contains(&(3.0, 0.0)));
    }

    #[test]
    fn one_point_is_one_dot_and_invalid_nets_are_rejected() {
        let mut values = [0; 13];
        values[0] = 1;
        values[1] = 1;
        let mut edges = Edges::default();
        control_net(1, &[point(7)], &values, &mut edges).unwrap();
        assert_eq!(edges.0, [(7.0, 7.0)]);
        let mut bad = point(0);
        bad.z = f32::NAN;
        assert!(control_net(1, &[bad], &values, &mut edges).is_err());
        values[0] = u32::MAX;
        values[1] = u32::MAX;
        assert!(control_net(1, &[point(0)], &values, &mut edges).is_err());
    }

    #[test]
    fn grouped_references_are_counted_and_block_contours_stay_separate() {
        fn record(data: &mut Vec<u8>, id: u32) {
            data.push(b':');
            data.extend(id.to_le_bytes());
            data.extend([0; 140 + 64]); // Object base and group matrix.
        }
        let mut data = b"SILKIDEASIGN0100".to_vec();
        record(&mut data, 32);
        data.extend(2u16.to_le_bytes());
        record(&mut data, 99);
        data.extend(7u32.to_le_bytes());
        record(&mut data, 5);
        data.extend(2u32.to_le_bytes());
        data.extend([0; 7 * 4]);
        for count in [3u32, 2] {
            data.extend(count.to_le_bytes());
            data.extend(0u32.to_le_bytes());
        }
        for x in [1f32, 2., 3., 4., 5.] {
            data.extend(x.to_le_bytes());
            data.extend([0; 8]);
        }
        data.extend(b"%#");
        let doc = crate::model::parse_document(&data).unwrap();
        let mut edges = Edges::default();
        assert_eq!(walk(&doc, &mut edges).unwrap(), 1);
        assert_eq!(edges.0, [(1., 2.), (2., 3.), (3., 1.), (4., 5.)]);
    }
}
