//! Read JCD object streams and export stored geometry without external resources.
#![forbid(unsafe_code)]

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub mod export;
pub mod model;

pub const SIGNATURE: &[u8; 16] = b"SILKIDEASIGN0100";
pub const PREAMBLE_LEN: usize = 17;
pub const PROBE_LEN: usize = 25;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ContainerKind {
    /// Object stream starting with a marker or an empty 0xff stream.
    Model,
    /// Sentinel prefix (a complete sentinel is 17 bytes long).
    /// `SILKIDEASIGN0100#`.
    Sentinel,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Probe {
    pub kind: ContainerKind,
    pub byte_len: u64,
    /// First little-endian word after the 17-byte preamble, if present.
    /// Its semantics are intentionally not guessed.
    pub header_word_0: Option<u32>,
    /// Second little-endian word after the preamble, if present.
    pub header_word_1: Option<u32>,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    TooShort {
        actual: usize,
    },
    InvalidSignature,
    UnsupportedTerminator(u8),
    /// 数据在记录中途截断。
    Truncated {
        pos: usize,
        need: usize,
        remaining: usize,
    },
    /// 对象类型未知。
    UnknownType(i32),
    /// 容器或子对象标记无效。
    InvalidMarker {
        marker: u8,
        pos: usize,
    },
    /// 集合计数为负、超限或超出剩余字节数。
    InvalidCount {
        label: String,
        count: i64,
    },
    /// 终止符后有尾随字节。
    Trailing {
        count: usize,
    },
    /// 对象嵌套超过深度限制。
    TooDeep,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::TooShort { actual } => write!(
                f,
                "JCD preamble requires {PREAMBLE_LEN} bytes, found {actual}"
            ),
            Self::InvalidSignature => write!(f, "invalid JCD signature"),
            Self::UnsupportedTerminator(value) => {
                write!(f, "unsupported JCD preamble marker 0x{value:02x}")
            }
            Self::Truncated {
                pos,
                need,
                remaining,
            } => write!(
                f,
                "JCD truncated at offset {pos}: need {need}, remaining {remaining}"
            ),
            Self::UnknownType(id) => write!(f, "unknown JCD type id {id}"),
            Self::InvalidMarker { marker, pos } => {
                write!(f, "invalid JCD marker 0x{marker:02x} at offset {pos}")
            }
            Self::InvalidCount { label, count } => write!(f, "invalid JCD {label} count {count}"),
            Self::Trailing { count } => write!(f, "{count} trailing bytes after JCD terminator"),
            Self::TooDeep => write!(f, "JCD nesting exceeds {} levels", model::MAX_DEPTH),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Read at most 25 bytes. A valid prefix does not guarantee a complete document.
pub fn probe_file(path: impl AsRef<Path>) -> Result<Probe, Error> {
    let path = path.as_ref();
    let mut file = File::open(path).map_err(Error::Io)?;
    let byte_len = file.metadata().map_err(Error::Io)?.len();
    let mut prefix = [0_u8; PROBE_LEN];
    let mut read_len = 0;
    while read_len < prefix.len() {
        let count = file.read(&mut prefix[read_len..]).map_err(Error::Io)?;
        if count == 0 {
            break;
        }
        read_len += count;
    }
    probe_prefix(&prefix[..read_len], byte_len)
}

/// Check the prefix only. Use [model::parse_document] for structural validation.
pub fn probe_bytes(bytes: &[u8]) -> Result<Probe, Error> {
    probe_prefix(bytes, bytes.len() as u64)
}

fn probe_prefix(prefix: &[u8], byte_len: u64) -> Result<Probe, Error> {
    if prefix.len() < PREAMBLE_LEN {
        return Err(Error::TooShort {
            actual: prefix.len(),
        });
    }
    if &prefix[..SIGNATURE.len()] != SIGNATURE {
        return Err(Error::InvalidSignature);
    }

    let kind = match prefix[16] {
        b':' | b'%' | 0xff => ContainerKind::Model,
        b'#' => ContainerKind::Sentinel,
        other => return Err(Error::UnsupportedTerminator(other)),
    };

    Ok(Probe {
        kind,
        byte_len,
        header_word_0: read_u32(prefix, 17),
        header_word_1: read_u32(prefix, 21),
    })
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}
