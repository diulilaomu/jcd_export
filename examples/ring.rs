//! Render an original synthetic solitaire. No input model or material library is needed.
//! Run `cargo run --example ring -- ring.jpg` or append `--single` for one view.

use jcd_export::{
    export::{PreviewOptions, write_jpg},
    model::*,
};
use std::{
    env,
    f32::consts::TAU,
    fs::{self, File},
    io,
};

#[derive(Default)]
struct Mesh {
    points: Vec<Point>,
    indices: Vec<u32>,
}

impl Mesh {
    // Connect successive rings of vertices. Close the profile or cap both ends.
    fn sweep(&mut self, n: u32, rows: u32, closed: bool, at: impl Fn(u32, f32) -> [f32; 3]) {
        let start = self.points.len() as u32;
        for j in 0..rows {
            for i in 0..n {
                let [x, y, z] = at(j, TAU * i as f32 / n as f32);
                self.points.push(Point { x, y, z, flag: 0 });
                if closed || j + 1 < rows {
                    let a = start + j * n;
                    let b = start + (j + 1) % rows * n;
                    let k = (i + 1) % n;
                    self.indices
                        .extend([a + i, a + k, b + k, a + i, b + k, b + i]);
                }
            }
        }
        if !closed {
            let end = start + (rows - 1) * n;
            for i in 1..n - 1 {
                self.indices.extend([start, start + i + 1, start + i]);
                self.indices.extend([end, end + i, end + i + 1]);
            }
        }
    }

    fn object(self, layer: u32, material: &[u8]) -> MarkedObject {
        let mut identity = [0.0; 16];
        for i in [0, 5, 10, 15] {
            identity[i] = 1.0;
        }
        let base = ObjectBase {
            state_word: layer << 16,
            primary_matrix: identity,
            secondary_matrix: identity,
            packed_flags: 0,
            name: material.to_vec(),
        };
        MarkedObject {
            marker: b':',
            object: JcdObject::FacetMesh {
                pab: PointArrayBase {
                    base,
                    points: self.points,
                },
                polygon_sizes: vec![3; self.indices.len() / 3],
                vertex_indices: self.indices,
            },
        }
    }
}

fn solitaire() -> JcdDocument {
    // Millimetres. Keep a circular bore and broaden the shoulders under the stone.
    let mut band = Mesh::default();
    const PROFILE: u32 = 48;
    band.sweep(160, PROFILE, true, |row, angle| {
        let (s, c) = angle.sin_cos();
        let shoulder = (0.5 + 0.5 * c).powi(5);
        let (u, v) = (TAU * row as f32 / PROFILE as f32).sin_cos();
        let thickness = 0.84 + 0.46 * shoulder - 0.65 * shoulder.powi(8);
        let radius = 8.35 + thickness * (1.0 + v);
        [radius * s, (1.06 + shoulder * 0.65) * u, radius * c]
    });

    // A gallery rail ties together four tapered claws with rounded tips.
    let mut basket = Mesh::default();
    basket.sweep(64, 12, true, |row, angle| {
        let (s, c) = angle.sin_cos();
        let (u, v) = (TAU * row as f32 / 12.0).sin_cos();
        let radius = 3.11 + 0.23 * v;
        [radius * c, radius * s, 11.96 + 0.27 * u]
    });
    // Distance from the setting axis, height, claw radius.
    let claw = [
        (1.46, 9.02, 0.53),
        (2.45, 10.66, 0.46),
        (3.12, 11.96, 0.39),
        (4.09, 13.14, 0.36),
        (4.08, 13.40, 0.35),
        (3.92, 13.63, 0.28),
        (3.84, 13.72, 0.14),
    ];
    for degrees in [30.0_f32, 150.0, 210.0, 330.0] {
        let (s, c) = degrees.to_radians().sin_cos();
        basket.sweep(12, claw.len() as u32, false, |row, a| {
            let (r, z, width) = claw[row as usize];
            [r * c + width * a.cos(), r * s + width * a.sin(), z]
        });
    }

    // Stagger adjacent tiers by half a facet to cut the pavilion and crown.
    let mut gem = Mesh::default();
    let tiers = [
        (0.05, 9.78, 0.0),
        (1.56, 11.05, 0.5),
        (4.05, 13.18, 1.0),
        (4.05, 13.32, 1.0),
        (3.22, 14.01, 1.5),
        (2.29, 14.53, 2.0),
    ];
    gem.sweep(16, tiers.len() as u32, false, |row, a| {
        let (r, z, phase) = tiers[row as usize];
        let (s, c) = (a - phase * TAU / 16.0).sin_cos();
        [r * c, r * s, z]
    });
    JcdDocument::Model {
        objects: vec![
            band.object(0, b"gold"),
            basket.object(0, b"gold"),
            gem.object(1, b"sapphire"),
        ],
        terminator: b'#',
    }
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let usage = || io::Error::new(io::ErrorKind::InvalidInput, "ring OUTPUT.jpg [--single]");
    let path = args.next().ok_or_else(usage)?;
    let views = match args.next() {
        None => 4,
        Some(flag) if flag == "--single" && args.next().is_none() => 1,
        _ => return Err(usage()),
    };
    let doc = solitaire();
    let out = File::create_new(&path)?;
    if let Err(error) = write_jpg(
        &doc,
        out,
        &PreviewOptions {
            width: 1200,
            height: 900,
            views,
            ..Default::default()
        },
    ) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}
