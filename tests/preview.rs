use jcd_export::export::{PreviewOptions, render_rgb};
use jcd_export::model::{JcdDocument, parse_document};

const RECT: [[f32; 3]; 4] = [[0., 0., 0.], [6., 0., 0.], [6., 4., 0.], [0., 4., 0.]];

// A single polygon followed by a reference with no external library.
fn scene(vertices: &[[f32; 3]]) -> JcdDocument {
    let mut bytes = b"SILKIDEASIGN0100:".to_vec();
    bytes.extend(4u32.to_le_bytes());
    bytes.extend([0; 140]);
    let count = vertices.len() as u32;
    bytes.extend(count.to_le_bytes());
    for point in vertices {
        for value in point {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 4]);
    }
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(count.to_le_bytes());
    for index in 0..count {
        bytes.extend(index.to_le_bytes());
    }
    bytes.push(b':');
    bytes.extend(99u32.to_le_bytes());
    bytes.extend([0; 140 + 64 + 4]);
    bytes.push(b'#');
    parse_document(&bytes).unwrap()
}

fn options() -> PreviewOptions {
    PreviewOptions {
        width: 161,
        height: 129,
        ..Default::default()
    }
}

#[test]
fn rgb_shading_and_wireframe_count_geometry_once_per_sheet() {
    let doc = scene(&RECT);
    let mut opts = PreviewOptions {
        views: 4,
        ..options()
    };
    let (shaded, filled) = render_rgb(&doc, &opts).unwrap();
    assert_eq!(shaded.len(), 161 * 129 * 3);
    assert_eq!((filled.triangles, filled.segments), (2, 0));
    assert_eq!(filled.unresolved_references, 1);
    opts.wireframe = true;
    let (wire, edges) = render_rgb(&doc, &opts).unwrap();
    assert_eq!((edges.triangles, edges.segments), (0, 4));
    assert_eq!(edges.unresolved_references, 1);
    assert!(shaded != wire);
}

#[test]
fn fitting_removes_translation_and_uniform_scale() {
    let moved = RECT.map(|[x, y, z]| [8. * x - 32., 8. * y + 64., 8. * z + 16.]);
    let (a, _) = render_rgb(&scene(&RECT), &options()).unwrap();
    let (b, _) = render_rgb(&scene(&moved), &options()).unwrap();
    assert!(a.chunks_exact(3).any(|pixel| pixel[0] > 70));
    assert!(a == b, "fitted geometry should occupy the same pixels");
}

#[test]
fn concave_face_uses_only_the_original_boundary() {
    let [a, b, c, d] = RECT;
    let doc = scene(&[a, b, c, [3., 1., 0.], d]);
    let mut opts = options();
    let (fallback, report) = render_rgb(&doc, &opts).unwrap();
    assert_eq!(report.outline_fallbacks, 1);
    assert_eq!((report.triangles, report.segments), (0, 5));
    opts.wireframe = true;
    let (wire, report) = render_rgb(&doc, &opts).unwrap();
    assert_eq!(report.outline_fallbacks, 0);
    assert!(fallback == wire);
}

#[test]
fn rgb_rejects_invalid_dimensions_and_layout_but_ignores_jpeg_quality() {
    let doc = scene(&RECT);
    for (width, height, views) in [(127, 128, 1), (128, 4097, 2), (128, 128, 3)] {
        let opts = PreviewOptions {
            width,
            height,
            views,
            ..options()
        };
        assert!(render_rgb(&doc, &opts).is_err());
    }
    let opts = PreviewOptions {
        quality: 0,
        ..options()
    };
    assert!(render_rgb(&doc, &opts).is_ok());
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_validates_before_writing_and_preserves_io_errors() {
    use jcd_export::export::encode_jpg;
    let mut out = Vec::new();
    for (len, quality) in [(2, 95), (4, 95), (3, 0), (3, 101)] {
        assert!(encode_jpg(&[0; 4][..len], &mut out, 1, 1, quality).is_err());
        assert!(out.is_empty());
    }
    let err = encode_jpg(&[0; 3], &mut [0u8; 1][..], 1, 1, 95).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::WriteZero);
}
