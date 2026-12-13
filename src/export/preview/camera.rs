use super::{Point, Scene, V3, sub};

#[derive(Clone, Copy)]
pub(super) enum View {
    Front,
    Right,
    Top,
    Iso,
}

impl View {
    // X goes right, Y goes up and Z increases towards the viewer.
    fn project(self, point: Point) -> V3 {
        let [x, y, z] = point.map(f64::from);
        match self {
            Self::Front => [x, z, -y],
            Self::Right => [y, z, x],
            Self::Top => [x, y, z],
            Self::Iso => [
                (x + y) / 2f64.sqrt(),
                (-x + y + 2. * z) / 6f64.sqrt(),
                (x - y + z) / 3f64.sqrt(),
            ],
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Front => "FRONT",
            Self::Right => "RIGHT",
            Self::Top => "TOP",
            Self::Iso => "ISO",
        }
    }
}

pub(super) struct Camera {
    view: View,
    center: V3,
    scale: f64,
    offset: [f64; 2],
}

impl Camera {
    pub(super) fn fit(view: View, scene: &Scene, w: usize, h: usize, footer: usize) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let vertices = scene
            .triangles
            .iter()
            .flat_map(|(tri, _)| tri)
            .chain(scene.lines.iter().flat_map(|(line, _)| line));
        for &p in vertices {
            let xyz = view.project(p);
            for i in 0..3 {
                lo[i] = lo[i].min(xyz[i]);
                hi[i] = hi[i].max(xyz[i]);
            }
        }
        let center = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
        let extent = sub(hi, lo);
        let size = [w as f64, (h - footer) as f64];
        // Keep one scale for both axes. A single point has no span.
        let span = (extent[0] / size[0]).max(extent[1] / size[1]);
        let scale = if span > 0.0 { 0.855 / span } else { 1.0 };
        Self {
            view,
            center,
            scale,
            offset: size.map(|v| (v - 1.) * 0.5),
        }
    }

    pub(super) fn screen(&self, p: Point) -> V3 {
        let [x, y, z] = sub(self.view.project(p), self.center);
        [
            self.offset[0] + x * self.scale,
            self.offset[1] - y * self.scale,
            z * self.scale,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_and_depth_are_consistent() {
        let p = [3., 4., 5.];
        assert_eq!(View::Front.project(p), [3., 5., -4.]);
        assert_eq!(View::Right.project(p), [4., 5., 3.]);
        assert_eq!(View::Top.project(p), [3., 4., 5.]);
        let [x, y, z] = View::Iso.project([1., -1., 1.]);
        assert_eq!([x, y], [0., 0.]);
        assert!(z > 0.);
    }
}
