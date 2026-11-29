//! The binary format analyses cross IPC in (docs/DESIGN.md section 4:
//! curves travel as raw `f64` arrays, not JSON).
//!
//! Curve block, 8-byte aligned throughout:
//!
//! | Bytes | Content |
//! |---|---|
//! | 0..4 | `VGC1` |
//! | 4..8 | curve count, u32 little-endian |
//! | 8..12 | points per curve, u32 little-endian |
//! | 12..16 | zero |
//! | 16.. | each curve in turn, `points` f64 little-endian |
//!
//! Analysis message: `VGA1`, the header length as a u32 little-endian, the
//! header as UTF-8 JSON, zero bytes up to the next multiple of 8, then a
//! curve block holding the grid, the evaluated curve, the horizon curve and
//! the distribution's density, in that order, then the IV band's low and
//! high edges when the analysis has a band.

use serde::Serialize;
use serde::de::DeserializeOwned;

pub const CURVE_MAGIC: &[u8; 4] = b"VGC1";
pub const ANALYSIS_MAGIC: &[u8; 4] = b"VGA1";
/// Bytes before the first curve value in a curve block.
pub const CURVE_HEADER_BYTES: usize = 16;

/// Why bytes are not a payload.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PayloadError {
    #[error("bad magic bytes")]
    Magic,
    #[error("payload is truncated")]
    Truncated,
    #[error("curves have different lengths")]
    Ragged,
    #[error("header is not valid: {0}")]
    Header(String),
}

/// Curves of equal length as one block.
pub fn encode_curves(curves: &[&[f64]]) -> Result<Vec<u8>, PayloadError> {
    let points = curves.first().map_or(0, |c| c.len());
    if curves.iter().any(|c| c.len() != points) {
        return Err(PayloadError::Ragged);
    }
    let count = u32::try_from(curves.len()).map_err(|_| PayloadError::Ragged)?;
    let points_u32 = u32::try_from(points).map_err(|_| PayloadError::Ragged)?;
    let mut bytes = Vec::with_capacity(CURVE_HEADER_BYTES + 8 * points * curves.len());
    bytes.extend_from_slice(CURVE_MAGIC);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&points_u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    for curve in curves {
        for value in *curve {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    Ok(bytes)
}

/// The curves of a block, in order.
pub fn decode_curves(bytes: &[u8]) -> Result<Vec<Vec<f64>>, PayloadError> {
    if bytes.len() < CURVE_HEADER_BYTES {
        return Err(PayloadError::Truncated);
    }
    if &bytes[0..4] != CURVE_MAGIC {
        return Err(PayloadError::Magic);
    }
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let (count, points) = (word(4) as usize, word(8) as usize);
    let body = &bytes[CURVE_HEADER_BYTES..];
    if body.len() != 8 * count * points {
        return Err(PayloadError::Truncated);
    }
    let values: Vec<f64> = body
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| f64::from_le_bytes(*b))
        .collect();
    Ok((0..count)
        .map(|i| values[i * points..(i + 1) * points].to_vec())
        .collect())
}

/// A JSON header followed by a curve block.
pub fn encode_message<H: Serialize>(
    header: &H,
    curves: &[&[f64]],
) -> Result<Vec<u8>, PayloadError> {
    let json = serde_json::to_vec(header).map_err(|e| PayloadError::Header(e.to_string()))?;
    let length = u32::try_from(json.len()).map_err(|_| PayloadError::Header("too long".into()))?;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(ANALYSIS_MAGIC);
    bytes.extend_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes.extend_from_slice(&encode_curves(curves)?);
    Ok(bytes)
}

/// The header and curves of a message.
pub fn decode_message<H: DeserializeOwned>(
    bytes: &[u8],
) -> Result<(H, Vec<Vec<f64>>), PayloadError> {
    if bytes.len() < 8 {
        return Err(PayloadError::Truncated);
    }
    if &bytes[0..4] != ANALYSIS_MAGIC {
        return Err(PayloadError::Magic);
    }
    let length = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let json = bytes.get(8..8 + length).ok_or(PayloadError::Truncated)?;
    let header = serde_json::from_slice(json).map_err(|e| PayloadError::Header(e.to_string()))?;
    let block = (8 + length).next_multiple_of(8);
    let curves = decode_curves(bytes.get(block..).ok_or(PayloadError::Truncated)?)?;
    Ok((header, curves))
}
