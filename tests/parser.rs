use jcd_export::{
    ContainerKind, Error,
    model::{JcdDocument, JcdObject, parse_document},
    probe_bytes,
};

const SIGNATURE: &[u8] = b"SILKIDEASIGN0100";

// These fixtures are assembled directly from little-endian fields.
fn words(data: &mut Vec<u8>, values: &[u32]) {
    data.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn object(data: &mut Vec<u8>, marker: u8, id: u32) {
    data.push(marker);
    words(data, &[id, 0xfffe_0001]);
    words(data, &[1.0f32.to_bits(); 16]);
    words(data, &[0x1234]);
    words(data, &[2.0f32.to_bits(); 16]);
    words(data, &[2]);
    data.extend([0x81, 0xff]); // Keep non-UTF-8 material keys intact.
    if matches!(id, 5 | 32 | 99) {
        words(data, &[3.0f32.to_bits(); 16]);
    }
}

fn sample() -> Vec<u8> {
    let mut data = SIGNATURE.to_vec();
    object(&mut data, b'%', 2);
    words(
        &mut data,
        &[1, 1.5f32.to_bits(), 0x8000_0000, 0x7fc0_0007, 17],
    );
    words(&mut data, &[1, 2, 3, 4]);
    data.extend(5u16.to_le_bytes());

    object(&mut data, b':', 3);
    words(&mut data, &[0]); // No points.
    words(&mut data, &[9; 13]);
    data.extend(6u16.to_le_bytes());
    words(&mut data, &[1, 7, 10, 20, u32::MAX]);

    object(&mut data, b':', 4);
    words(&mut data, &[3]);
    let one = 1.0f32.to_bits();
    words(&mut data, &[0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, 0]);
    words(&mut data, &[1, 3, 0, 2, 1]);

    object(&mut data, b':', 5);
    words(&mut data, &[1, 0, 0, 0, 0, 0, 0, 0]);
    words(&mut data, &[1, 42, one, 0, 0]);

    object(&mut data, b':', 32);
    data.extend(2u16.to_le_bytes());
    object(&mut data, b':', 90);
    words(&mut data, &[2]);
    object(&mut data, b':', 99);
    words(&mut data, &[8]);
    data.extend([b'%', 0xff]);
    data
}

#[test]
fn parses_all_seven_types_and_preserves_raw_fields() {
    let data = sample();
    assert_eq!(probe_bytes(&data).unwrap().kind, ContainerKind::Model);
    let JcdDocument::Model {
        objects,
        terminator,
    } = parse_document(&data).unwrap()
    else {
        panic!("expected a model");
    };
    assert_eq!(terminator, 0xff);
    assert_eq!(objects.len(), 5);
    assert_eq!(objects[0].marker, b'%');

    let JcdObject::Curve {
        pab,
        params,
        options,
    } = &objects[0].object
    else {
        panic!("expected a curve");
    };
    assert_eq!(pab.base.state_word, 0xfffe_0001);
    assert_eq!(pab.base.primary_matrix, [1.0; 16]);
    assert_eq!(pab.base.secondary_matrix, [2.0; 16]);
    assert_eq!(pab.base.packed_flags, 0x1234);
    assert_eq!(pab.base.name, [0x81, 0xff]);
    assert_eq!(pab.points[0].x, 1.5);
    assert_eq!(pab.points[0].y.to_bits(), 0x8000_0000);
    assert_eq!(pab.points[0].z.to_bits(), 0x7fc0_0007);
    assert_eq!(pab.points[0].flag, 17);
    assert_eq!(*params, [1, 2, 3, 4]);
    assert_eq!(*options, 5);

    let JcdObject::Surface {
        values,
        options,
        records,
        terminator,
        ..
    } = &objects[1].object
    else {
        panic!("expected a surface");
    };
    assert_eq!(*values, [9; 13]);
    assert_eq!(*options, 6);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].tag, 7);
    assert_eq!(records[0].pairs, [[10, 20]]);
    assert_eq!(*terminator, -1);

    let JcdObject::FacetMesh {
        pab,
        polygon_sizes,
        vertex_indices,
    } = &objects[2].object
    else {
        panic!("expected a mesh");
    };
    assert_eq!(pab.points[2].y, 1.0);
    assert_eq!(polygon_sizes.as_slice(), &[3]);
    assert_eq!(vertex_indices.as_slice(), &[0, 2, 1]);

    let JcdObject::Block {
        gmb,
        segments,
        points,
        ..
    } = &objects[3].object
    else {
        panic!("expected a block");
    };
    assert_eq!(gmb.group_transform, [3.0; 16]);
    assert_eq!(segments[0].metadata, 42);
    assert_eq!(points.as_slice(), &[[1.0, 0.0, 0.0]]);

    let JcdObject::Group {
        subtype,
        children,
        terminator,
        ..
    } = &objects[4].object
    else {
        panic!("expected a group");
    };
    assert_eq!(*subtype, 2);
    assert_eq!(*terminator, b'%');
    assert_eq!(children.len(), 2);
    assert!(matches!(children[0], JcdObject::AxisGuide { axis: 2, .. }));
    assert!(matches!(
        children[1],
        JcdObject::IndexedRef {
            reference_index: 8,
            ..
        }
    ));
}

#[test]
fn probe_only_reads_the_prefix() {
    let mut data = SIGNATURE.to_vec();
    data.push(b':');
    words(&mut data, &[2, 0x0102_0304]);
    let probe = probe_bytes(&data).unwrap();
    assert_eq!(probe.kind, ContainerKind::Model);
    assert_eq!(probe.byte_len, 25);
    assert_eq!(probe.header_word_0, Some(2));
    assert_eq!(probe.header_word_1, Some(0x0102_0304));
    assert!(matches!(
        parse_document(&data),
        Err(Error::Truncated { .. })
    ));
}

#[test]
fn distinguishes_sentinel_and_empty_model() {
    let mut data = SIGNATURE.to_vec();
    data.push(b'#');
    assert_eq!(probe_bytes(&data).unwrap().kind, ContainerKind::Sentinel);
    assert!(matches!(parse_document(&data), Ok(JcdDocument::Sentinel)));
    data.push(0);
    assert!(matches!(
        parse_document(&data),
        Err(Error::Trailing { count: 1 })
    ));

    let mut empty = SIGNATURE.to_vec();
    empty.push(0xff);
    assert_eq!(probe_bytes(&empty).unwrap().kind, ContainerKind::Model);
    assert!(
        matches!(parse_document(&empty), Ok(JcdDocument::Model { objects, .. }) if objects.is_empty())
    );
}

#[test]
fn rejects_every_truncated_prefix_and_trailing_bytes() {
    let mut data = sample();
    for len in 0..data.len() {
        assert!(
            parse_document(&data[..len]).is_err(),
            "accepted {len} bytes"
        );
    }
    data.push(b'#');
    assert!(matches!(
        parse_document(&data),
        Err(Error::Trailing { count: 1 })
    ));
}

#[test]
fn rejects_invalid_signature_marker_and_type() {
    let mut data = SIGNATURE.to_vec();
    data.push(b'?');
    assert!(probe_bytes(&data).is_err());
    assert!(matches!(
        parse_document(&data),
        Err(Error::InvalidMarker { pos: 16, .. })
    ));
    data[16] = b':';
    words(&mut data, &[555]);
    assert!(matches!(
        parse_document(&data),
        Err(Error::UnknownType(555))
    ));
    data[0] = 0;
    assert!(matches!(
        parse_document(&data),
        Err(Error::InvalidSignature)
    ));
}

#[test]
fn rejects_oversized_surface_parameter_list() {
    let mut data = SIGNATURE.to_vec();
    object(&mut data, b':', 3);
    words(&mut data, &[0; 14]); // Point count and 13 surface fields.
    data.extend(0u16.to_le_bytes());
    words(&mut data, &[i32::MAX as u32, 7]);
    assert!(matches!(
        parse_document(&data),
        Err(Error::InvalidCount { .. })
    ));
}

#[test]
fn rejects_negative_or_impossible_collection_sizes() {
    for fields in [
        &[u32::MAX][..],
        &[i32::MAX as u32],
        &[0, 1, u32::MAX],
        &[0, 1, 3, 0, 1],
    ] {
        let mut data = SIGNATURE.to_vec();
        object(&mut data, b':', 4);
        words(&mut data, fields);
        data.push(b'#');
        assert!(matches!(
            parse_document(&data),
            Err(Error::InvalidCount { .. })
        ));
    }
}

fn nested(groups: usize, child_marker: u8) -> Vec<u8> {
    let mut data = SIGNATURE.to_vec();
    for _ in 0..groups {
        object(&mut data, b':', 32);
        data.extend(2u16.to_le_bytes());
    }
    object(&mut data, child_marker, 90);
    words(&mut data, &[0]);
    data.extend(std::iter::repeat_n(0xff, groups));
    data.push(b'#');
    data
}

#[test]
fn checks_child_markers_and_counts_root_as_depth_one() {
    assert!(parse_document(&nested(31, b':')).is_ok());
    assert!(matches!(
        parse_document(&nested(32, b':')),
        Err(Error::TooDeep)
    ));
    assert!(matches!(
        parse_document(&nested(1, b'#')),
        Err(Error::InvalidMarker { marker: b'#', .. })
    ));
}
