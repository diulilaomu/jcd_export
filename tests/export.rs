use jcd_export::export::{write_inventory, write_obj, write_points, write_stl};
use jcd_export::model::{JcdDocument, parse_document};
use std::fs;
use std::io::sink;
use std::process::Command;

fn record(bytes: &mut Vec<u8>, kind: u32, flags: u32) {
    bytes.push(b':');
    bytes.extend(kind.to_le_bytes());
    bytes.extend(0xfffe0001u32.to_le_bytes()); // layer -2
    bytes.extend([0; 64]);
    bytes.extend(flags.to_le_bytes());
    bytes.extend([0; 64]);
    bytes.extend(5u32.to_le_bytes());
    bytes.extend(b"unusd");
}

fn mesh(bytes: &mut Vec<u8>, flags: u32, indices: &[u32]) {
    record(bytes, 4, flags);
    bytes.extend(4u32.to_le_bytes());
    for [x, y] in [[0f32, 0f32], [1., 0.], [1., 1.], [0., 1.]] {
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes.extend(0f32.to_le_bytes());
        bytes.extend(19u32.to_le_bytes());
    }
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((indices.len() as u32).to_le_bytes());
    for i in indices {
        bytes.extend(i.to_le_bytes());
    }
}

fn sample(flags: u32, indices: &[u32]) -> Vec<u8> {
    let mut bytes = b"SILKIDEASIGN0100".to_vec();
    mesh(&mut bytes, flags, indices);
    bytes.push(b'#');
    bytes
}

fn document(flags: u32, indices: &[u32]) -> JcdDocument {
    parse_document(&sample(flags, indices)).unwrap()
}

#[test]
fn groups_preserve_ids_and_obj_offsets_and_reverse_each_polygon() {
    let mut data = b"SILKIDEASIGN0100".to_vec();
    record(&mut data, 32, 0);
    data.extend([0; 64 + 2]);
    mesh(&mut data, 0, &[0, 1, 2]);
    data.push(b'%');
    mesh(&mut data, 1 << 18, &[0, 1, 2, 3]);
    data.push(b'#');
    let doc = parse_document(&data).unwrap();

    let mut table = Vec::new();
    write_inventory(&doc, &mut table).unwrap();
    assert_eq!(
        table,
        b"id,parent,type,layer,points,polygons\n1,0,32,-2,0,0\n2,1,4,-2,4,1\n3,0,4,-2,4,1\n"
    );

    let mut points = Vec::new();
    write_points(&doc, &mut points).unwrap();
    let csv = String::from_utf8(points).unwrap();
    assert_eq!(csv.lines().count(), 9);
    assert!(csv.contains("2,4,0,0,0,0,19\n"));
    assert!(csv.ends_with("3,4,3,0,1,0,19\n"));

    let mut obj = Vec::new();
    write_obj(&doc, &mut obj).unwrap();
    let text = String::from_utf8(obj).unwrap();
    assert!(text.starts_with("o mesh_2\n"));
    assert!(text.contains("f 1 2 3\no mesh_3\n"));
    assert!(text.ends_with("f 5 8 7 6\n"));
    assert!(!text.contains("unusd"));
    let mut stl = Vec::new();
    assert!(write_stl(&doc, &mut stl).is_err());
    assert!(stl.is_empty());
}

#[test]
fn binary_stl_has_little_endian_count_normal_winding_and_attribute() {
    for (flags, nz, second_y) in [(0, 1.0f32, 0.0f32), (1 << 18, -1., 1.)] {
        let doc = document(flags, &[0, 1, 2]);
        let mut out = Vec::new();
        write_stl(&doc, &mut out).unwrap();
        assert_eq!(out.len(), 134);
        assert_eq!(&out[80..84], &1u32.to_le_bytes());
        assert_eq!(&out[92..96], &nz.to_le_bytes());
        assert_eq!(&out[112..116], &second_y.to_le_bytes());
        assert_eq!(&out[132..], &[0, 0]);
    }
}

#[test]
fn invalid_topology_and_non_finite_vertices_fail_explicitly() {
    for doc in [
        JcdDocument::Sentinel,
        document(0, &[0, 1]),
        document(0, &[0, 1, 4]),
    ] {
        assert!(write_obj(&doc, sink()).is_err());
        assert!(write_stl(&doc, sink()).is_err());
    }
    assert!(write_stl(&document(0, &[0, 1, 1]), sink()).is_err());
    let mut data = sample(0, &[0, 1, 2]);
    let point_start = 16 + 1 + 4 + 140 + 5 + 4;
    data[point_start..point_start + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    let doc = parse_document(&data).unwrap();
    assert!(write_obj(&doc, sink()).is_err());
    assert!(write_stl(&doc, sink()).is_err());
    assert!(write_points(&doc, sink()).is_err());
}

#[test]
fn csv_keeps_control_points_separate_from_block_points() {
    let mut data = b"SILKIDEASIGN0100".to_vec();
    for kind in [2, 3] {
        record(&mut data, kind, 0);
        data.extend(1u32.to_le_bytes());
        data.extend([0; 12]);
        data.extend(19u32.to_le_bytes());
        if kind == 2 {
            data.extend([0; 18]);
        } else {
            data.extend([0; 54]);
            data.extend((-1i32).to_le_bytes());
        }
    }
    record(&mut data, 5, 0);
    data.extend([0; 64]);
    data.extend(1u32.to_le_bytes());
    data.extend([0; 28]);
    data.extend(1u32.to_le_bytes());
    data.extend([0; 4]);
    data.extend(0.5f32.to_le_bytes());
    data.extend([0; 8]);
    data.push(b'#');
    let doc = parse_document(&data).unwrap();
    let mut out = Vec::new();
    write_points(&doc, &mut out).unwrap();
    assert_eq!(
        out,
        b"id,type,index,x,y,z,flag\n1,2,0,0,0,0,19\n2,3,0,0,0,0,19\n3,5,0,0.5,0,0,\n"
    );
    assert!(write_obj(&doc, sink()).is_err());
    assert!(write_stl(&doc, sink()).is_err());
}

#[test]
fn cli_never_overwrites_and_removes_incomplete_output() {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.0.join("sample.jcd"));
            let _ = fs::remove_file(self.0.join("sample.stl"));
            let _ = fs::remove_dir(&self.0);
        }
    }
    let dir = std::env::temp_dir().join(format!("jcd-export-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let input = scratch.0.join("sample.jcd");
    let output = scratch.0.join("sample.stl");
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_jcd-export"))
            .arg("stl")
            .arg(&input)
            .arg(&output)
            .output()
            .unwrap()
            .status
            .success()
    };

    fs::write(&input, sample(0, &[0, 1, 1])).unwrap();
    assert!(!invoke());
    assert!(!output.exists());
    let original = sample(0, &[0, 1, 2]);
    fs::write(&input, &original).unwrap();
    assert!(invoke());
    assert_eq!(fs::metadata(&output).unwrap().len(), 134);
    fs::write(&output, b"keep").unwrap();
    assert!(!invoke());
    assert_eq!(fs::read(&output).unwrap(), b"keep");
    assert_eq!(fs::read(&input).unwrap(), original);
}
