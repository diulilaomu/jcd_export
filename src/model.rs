//! JCD 对象记录与只读解析。未知字段保留文件中的原值。

use crate::{Error, SIGNATURE};

/// 翻转网格面方向，保留每个多边形的起始点。
pub const FACET_REVERSED: u32 = 1 << 18;

/// 列主序 4×4 矩阵。
pub type Mat16 = [f32; 16];

const MAX_COLLECTION_ITEMS: i64 = 100_000_000;
/// 根对象深度为 1。
pub const MAX_DEPTH: u32 = 32;

/// 所有对象的公共字段，按状态字、主矩阵、标志、次矩阵和带长度的材质键存储。
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectBase {
    pub state_word: u32,
    pub primary_matrix: Mat16,
    pub packed_flags: u32,
    pub secondary_matrix: Mat16,
    /// 材质键按原始字节保留，可能不是 UTF-8。
    pub name: Vec<u8>,
}

impl ObjectBase {
    /// 状态字高 16 位的有符号图层值。
    pub const fn loaded_layer(&self) -> i32 {
        (self.state_word as i32) >> 16
    }
}

/// 一个点占 16 字节，包含三个坐标和一个标志字。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub flag: u32,
}

/// Type 2、3、4 共有的对象头和点数组。
#[derive(Clone, Debug, PartialEq)]
pub struct PointArrayBase {
    pub base: ObjectBase,
    pub points: Vec<Point>,
}

/// Type 5、32、99 共有的对象头和组变换矩阵。
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMatrixBase {
    pub base: ObjectBase,
    pub group_transform: Mat16,
}

/// Type 3 参数记录（变长链，以负数终止）。
#[derive(Clone, Debug, PartialEq)]
pub struct Type3Record {
    pub count: i32,
    pub tag: i32,
    pub pairs: Vec<[u32; 2]>,
}

/// Type 5 轮廓段的点数和元数据。
#[derive(Clone, Debug, PartialEq)]
pub struct Type5Segment {
    pub count: i32,
    pub metadata: u32,
}

/// 七类 JCD 对象。未解释的参数按文件顺序存放。
#[derive(Clone, Debug, PartialEq)]
pub enum JcdObject {
    /// Type 2 曲线，保留点数组、四个参数和选项。
    Curve {
        pab: PointArrayBase,
        params: [u32; 4],
        options: u16,
    },
    /// Type 3 曲面，保留控制点、参数、选项和变长记录链。
    Surface {
        pab: PointArrayBase,
        values: [u32; 13],
        options: u16,
        records: Vec<Type3Record>,
        terminator: i32,
    },
    /// Type 4 网格，按各多边形的顶点数拆分连续的索引表。
    FacetMesh {
        pab: PointArrayBase,
        polygon_sizes: Vec<i32>,
        vertex_indices: Vec<u32>,
    },
    /// Type 5 块，首个参数为段数，所有段共用一个点表。
    Block {
        gmb: GroupMatrixBase,
        values: [u32; 8],
        segments: Vec<Type5Segment>,
        points: Vec<[f32; 3]>,
    },
    /// Type 32 组，子对象流以 '%' 或 0xff 结束。
    Group {
        gmb: GroupMatrixBase,
        subtype: u16,
        children: Vec<JcdObject>,
        terminator: u8,
    },
    /// Type 90 辅助轴，保留原始的轴编号。
    AxisGuide { base: ObjectBase, axis: i32 },
    /// Type 99 索引引用，只读取编号。
    IndexedRef {
        gmb: GroupMatrixBase,
        reference_index: i32,
    },
}

impl JcdObject {
    pub fn base(&self) -> &ObjectBase {
        match self {
            Self::Curve { pab, .. } | Self::Surface { pab, .. } | Self::FacetMesh { pab, .. } => {
                &pab.base
            }
            Self::Block { gmb, .. } | Self::Group { gmb, .. } | Self::IndexedRef { gmb, .. } => {
                &gmb.base
            }
            Self::AxisGuide { base, .. } => base,
        }
    }

    /// 该对象的 32 位 type ID。
    pub fn type_id(&self) -> i32 {
        match self {
            JcdObject::Curve { .. } => 2,
            JcdObject::Surface { .. } => 3,
            JcdObject::FacetMesh { .. } => 4,
            JcdObject::Block { .. } => 5,
            JcdObject::Group { .. } => 32,
            JcdObject::AxisGuide { .. } => 90,
            JcdObject::IndexedRef { .. } => 99,
        }
    }
}

/// 带容器 marker（':' 或 '%'）的顶层对象。
#[derive(Clone, Debug, PartialEq)]
pub struct MarkedObject {
    pub marker: u8,
    pub object: JcdObject,
}

/// JCD 文档可以是 17 字节哨兵或对象流模型。
#[derive(Clone, Debug, PartialEq)]
pub enum JcdDocument {
    /// `SILKIDEASIGN0100#`（17 字节，无对象）。
    Sentinel,
    /// `SILKIDEASIGN0100` + (marker + object)* + terminator（'#' 或 0xff）。
    Model {
        objects: Vec<MarkedObject>,
        terminator: u8,
    },
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.remaining() {
            return Err(Error::Truncated {
                pos: self.pos,
                need: n,
                remaining: self.remaining(),
            });
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, Error> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn mat16(&mut self) -> Result<Mat16, Error> {
        let mut m = [0.0f32; 16];
        for slot in m.iter_mut() {
            *slot = f32::from_bits(self.u32()?);
        }
        Ok(m)
    }
    /// 校验集合计数范围与字节可用性。
    fn ensure_collection(&self, count: i64, item_size: usize, label: &str) -> Result<(), Error> {
        if !(0..=MAX_COLLECTION_ITEMS).contains(&count) {
            return Err(Error::InvalidCount {
                label: label.to_string(),
                count,
            });
        }
        let bytes = (count as usize).saturating_mul(item_size);
        if bytes > self.remaining() {
            return Err(Error::InvalidCount {
                label: format!("{label} exceeds file"),
                count,
            });
        }
        Ok(())
    }
}

fn parse_base(r: &mut Reader) -> Result<ObjectBase, Error> {
    let state_word = r.u32()?;
    let primary_matrix = r.mat16()?;
    let packed_flags = r.u32()?;
    let secondary_matrix = r.mat16()?;
    let name_len = r.i32()?;
    r.ensure_collection(name_len as i64, 1, "object name")?;
    let name = r.take(name_len as usize)?.to_vec();
    Ok(ObjectBase {
        state_word,
        primary_matrix,
        packed_flags,
        secondary_matrix,
        name,
    })
}

fn parse_point_array_base(r: &mut Reader) -> Result<PointArrayBase, Error> {
    let base = parse_base(r)?;
    let point_count = r.i32()?;
    r.ensure_collection(point_count as i64, 16, "point array")?;
    let mut points = Vec::with_capacity(point_count as usize);
    for _ in 0..point_count {
        let x = f32::from_bits(r.u32()?);
        let y = f32::from_bits(r.u32()?);
        let z = f32::from_bits(r.u32()?);
        let flag = r.u32()?;
        points.push(Point { x, y, z, flag });
    }
    Ok(PointArrayBase { base, points })
}

fn parse_group_matrix_base(r: &mut Reader) -> Result<GroupMatrixBase, Error> {
    let base = parse_base(r)?;
    let group_transform = r.mat16()?;
    Ok(GroupMatrixBase {
        base,
        group_transform,
    })
}

fn parse_object(r: &mut Reader, depth: u32) -> Result<JcdObject, Error> {
    if depth > MAX_DEPTH {
        return Err(Error::TooDeep);
    }
    let type_id = r.i32()?;
    match type_id {
        90 => {
            let base = parse_base(r)?;
            let axis = r.i32()?;
            Ok(JcdObject::AxisGuide { base, axis })
        }
        2 => {
            let pab = parse_point_array_base(r)?;
            let mut params = [0u32; 4];
            for p in params.iter_mut() {
                *p = r.u32()?;
            }
            let options = r.u16()?;
            Ok(JcdObject::Curve {
                pab,
                params,
                options,
            })
        }
        3 => {
            let pab = parse_point_array_base(r)?;
            let mut values = [0u32; 13];
            for v in values.iter_mut() {
                *v = r.u32()?;
            }
            let options = r.u16()?;
            let mut records = Vec::new();
            let terminator = loop {
                let count = r.i32()?;
                if count < 0 {
                    break count;
                }
                let tag = r.i32()?;
                r.ensure_collection(count as i64, 8, "type3 parameter pairs")?;
                let mut pairs = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let a = r.u32()?;
                    let b = r.u32()?;
                    pairs.push([a, b]);
                }
                records.push(Type3Record { count, tag, pairs });
            };
            Ok(JcdObject::Surface {
                pab,
                values,
                options,
                records,
                terminator,
            })
        }
        4 => {
            let pab = parse_point_array_base(r)?;
            let polygon_count = r.i32()?;
            r.ensure_collection(polygon_count as i64, 4, "polygon sizes")?;
            let mut polygon_sizes = Vec::with_capacity(polygon_count as usize);
            let mut index_count: i64 = 0;
            for _ in 0..polygon_count {
                let size = r.i32()?;
                if size < 0 {
                    return Err(Error::InvalidCount {
                        label: "polygon size".to_string(),
                        count: size as i64,
                    });
                }
                index_count += size as i64;
                polygon_sizes.push(size);
            }
            r.ensure_collection(index_count, 4, "polygon indices")?;
            let mut vertex_indices = Vec::with_capacity(index_count as usize);
            for _ in 0..index_count {
                vertex_indices.push(r.u32()?);
            }
            Ok(JcdObject::FacetMesh {
                pab,
                polygon_sizes,
                vertex_indices,
            })
        }
        5 => {
            let gmb = parse_group_matrix_base(r)?;
            let mut values = [0u32; 8];
            for v in values.iter_mut() {
                *v = r.u32()?;
            }
            let segment_count = values[0] as i64;
            r.ensure_collection(segment_count, 8, "type5 segments")?;
            let mut segments = Vec::with_capacity(segment_count as usize);
            let mut total_points: i64 = 0;
            for _ in 0..segment_count {
                let count = r.i32()?;
                if count < 0 {
                    return Err(Error::InvalidCount {
                        label: "type5 segment point count".to_string(),
                        count: count as i64,
                    });
                }
                let metadata = r.u32()?;
                total_points += count as i64;
                segments.push(Type5Segment { count, metadata });
            }
            r.ensure_collection(total_points, 12, "type5 points")?;
            let mut points = Vec::with_capacity(total_points as usize);
            for _ in 0..total_points {
                let x = f32::from_bits(r.u32()?);
                let y = f32::from_bits(r.u32()?);
                let z = f32::from_bits(r.u32()?);
                points.push([x, y, z]);
            }
            Ok(JcdObject::Block {
                gmb,
                values,
                segments,
                points,
            })
        }
        32 => {
            let gmb = parse_group_matrix_base(r)?;
            let subtype = r.u16()?;
            let mut children = Vec::new();
            let terminator = loop {
                let marker = r.u8()?;
                if marker == b'%' || marker == 0xff {
                    break marker;
                }
                if marker != b':' {
                    return Err(Error::InvalidMarker {
                        marker,
                        pos: r.pos - 1,
                    });
                }
                children.push(parse_object(r, depth + 1)?);
            };
            Ok(JcdObject::Group {
                gmb,
                subtype,
                children,
                terminator,
            })
        }
        99 => {
            let gmb = parse_group_matrix_base(r)?;
            let reference_index = r.i32()?;
            Ok(JcdObject::IndexedRef {
                gmb,
                reference_index,
            })
        }
        other => Err(Error::UnknownType(other)),
    }
}

/// 解析整个 JCD 文档（签名 + 对象流 / 哨兵）。
pub fn parse_document(data: &[u8]) -> Result<JcdDocument, Error> {
    if data.len() < SIGNATURE.len() + 1 {
        return Err(Error::TooShort { actual: data.len() });
    }
    if &data[..SIGNATURE.len()] != SIGNATURE {
        return Err(Error::InvalidSignature);
    }
    let mut r = Reader::new(data);
    r.pos = SIGNATURE.len();
    let first = r.u8()?;
    if first == b'#' {
        if r.pos != data.len() {
            return Err(Error::Trailing {
                count: data.len() - r.pos,
            });
        }
        return Ok(JcdDocument::Sentinel);
    }
    let mut objects = Vec::new();
    let mut marker = first;
    loop {
        if marker == b'#' || marker == 0xff {
            break;
        }
        if marker != b':' && marker != b'%' {
            return Err(Error::InvalidMarker {
                marker,
                pos: r.pos - 1,
            });
        }
        let object = parse_object(&mut r, 1)?;
        objects.push(MarkedObject { marker, object });
        marker = r.u8()?;
    }
    if r.pos != data.len() {
        return Err(Error::Trailing {
            count: data.len() - r.pos,
        });
    }
    Ok(JcdDocument::Model {
        objects,
        terminator: marker,
    })
}
