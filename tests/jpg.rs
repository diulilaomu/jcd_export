#![cfg(feature = "jpeg")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn record(kind: u32) -> Vec<u8> {
    let mut data = b"SILKIDEASIGN0100:".to_vec();
    data.extend(kind.to_le_bytes());
    data.extend([0; 140]); // State, two matrices, flags and an empty material key.
    data
}

fn triangle(last_index: u32) -> Vec<u8> {
    let mut data = record(4);
    data.extend(3u32.to_le_bytes());
    for point in [[0f32, 0., 0.], [3., 1., 0.], [1., 0., 2.]] {
        for value in point {
            data.extend(value.to_le_bytes());
        }
        data.extend([0; 4]);
    }
    for value in [1, 3, 0, 1, last_index] {
        data.extend(value.to_le_bytes());
    }
    data.push(b'#');
    data
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("jcd-jpg-{label}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn run(&self, input: &[u8], command: &str, options: &[&str], success: bool) {
        let source = self.0.join("sample.jcd");
        let target = self.0.join("view.jpg");
        fs::write(&source, input).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_jcd-export"))
            .arg(command)
            .arg(&source)
            .arg(&target)
            .args(options)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            success,
            "{command} {options:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fs::read(source).unwrap(), input);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("sample.jcd"));
        let _ = fs::remove_file(self.0.join("view.jpg"));
        let _ = fs::remove_dir(&self.0);
    }
}

// Follow segment lengths so marker-like bytes inside metadata cannot match.
fn jpeg_size(data: &[u8]) -> (u16, u16) {
    assert!(data.starts_with(&[0xff, 0xd8]) && data.ends_with(&[0xff, 0xd9]));
    let word = |i: usize| u16::from_be_bytes([data[i], data[i + 1]]);
    let mut pos = 2;
    let mut size = None;
    loop {
        assert_eq!(data[pos], 0xff);
        let len = usize::from(word(pos + 2));
        assert!(len >= 2 && pos + 2 + len < data.len() - 2);
        match data[pos + 1] {
            0xc0..=0xc2 => {
                assert!(len >= 8);
                size = Some((word(pos + 7), word(pos + 5)));
            }
            0xda => return size.expect("missing JPEG frame before image scan"),
            _ => {}
        }
        pos += 2 + len;
    }
}

#[test]
fn default_jpg_preserves_source_and_refuses_overwrite() {
    let scratch = Scratch::new("default");
    let target = scratch.0.join("view.jpg");
    scratch.run(&triangle(2), "jpg", &[], true);
    assert_eq!(jpeg_size(&fs::read(&target).unwrap()), (1024, 1024));
    fs::write(&target, b"keep").unwrap();
    scratch.run(&triangle(2), "jpg", &[], false);
    assert_eq!(fs::read(target).unwrap(), b"keep");
}

#[test]
fn jpeg_alias_accepts_layouts_quality_limits_and_wireframe() {
    let scratch = Scratch::new("options");
    let target = scratch.0.join("view.jpg");
    for (views, quality) in [("1", "1"), ("2", "95"), ("4", "100")] {
        let options = [
            "--size",
            "321x239",
            "--views",
            views,
            "--quality",
            quality,
            "--wireframe",
        ];
        scratch.run(&triangle(2), "jpeg", &options, true);
        assert_eq!(jpeg_size(&fs::read(&target).unwrap()), (321, 239));
        fs::remove_file(&target).unwrap();
    }
}

#[test]
fn invalid_options_leave_no_output() {
    let scratch = Scratch::new("arguments");
    for options in [
        &["--size", "127x256"][..],
        &["--size", "256x4097"],
        &["--size", "256"],
        &["--views", "3"],
        &["--quality", "0"],
        &["--quality", "101"],
        &["--quality"],
        &["--unknown"],
    ] {
        scratch.run(&triangle(2), "jpg", options, false);
        assert!(!scratch.0.join("view.jpg").exists());
    }
}

#[test]
fn empty_reference_only_and_invalid_mesh_leave_no_output() {
    let scratch = Scratch::new("geometry");
    let mut reference = record(99);
    reference.extend([0; 64 + 4]); // Group transform and reference index.
    reference.push(b'#');
    assert!(jcd_export::model::parse_document(&reference).is_ok());
    for input in [b"SILKIDEASIGN0100#".to_vec(), reference, triangle(3)] {
        scratch.run(&input, "jpg", &[], false);
        assert!(!scratch.0.join("view.jpg").exists());
    }
}
