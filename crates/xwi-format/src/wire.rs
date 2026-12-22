//! Little-endian primitives and TLV framing shared by every xWI binary format.

use crate::error::{FormatError, Result};

/// One TLV record: `tag u16 | version u16 | length u32 | payload[length]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tlv<'a> {
    pub tag: u16,
    pub version: u16,
    pub payload: &'a [u8],
}

/// Append `length u32 | data` (the spec's `bytes`).
pub fn put_bytes(out: &mut Vec<u8>, data: &[u8]) {
    let len = u32::try_from(data.len()).expect("bytes field longer than u32");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(data);
}

/// Append `length u32 | utf8`.
pub fn put_str(out: &mut Vec<u8>, value: &str) {
    put_bytes(out, value.as_bytes());
}

/// Append a TLV record.
pub fn put_tlv(out: &mut Vec<u8>, tag: u16, version: u16, payload: &[u8]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&version.to_le_bytes());
    let len = u32::try_from(payload.len()).expect("TLV payload longer than u32");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
}

/// Append a version-1 TLV record.
pub fn put_tlv1(out: &mut Vec<u8>, tag: u16, payload: &[u8]) {
    put_tlv(out, tag, 1, payload);
}

/// Build a single version-1 TLV record in its own buffer.
pub fn tlv1(tag: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    put_tlv1(&mut out, tag, payload);
    out
}

/// Bounds-checked cursor over a byte slice. Every read is checked; there is
/// no unchecked pointer arithmetic anywhere in the crate.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos == self.buf.len()
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let left = self.remaining();
        if n > left {
            return Err(FormatError::Truncated {
                offset: self.pos,
                needed: n - left,
            });
        }
        let out = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> Result<u64> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// `length u32 | data`
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    /// `length u32 | utf8` without a NUL terminator.
    pub fn string(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| FormatError::InvalidUtf8("string"))
    }

    /// Next TLV record, or `None` when the buffer is exhausted.
    pub fn tlv(&mut self) -> Result<Option<Tlv<'a>>> {
        if self.is_empty() {
            return Ok(None);
        }
        let tag = self.u16()?;
        let version = self.u16()?;
        let len = self.u32()? as usize;
        let payload = self.take(len)?;
        Ok(Some(Tlv {
            tag,
            version,
            payload,
        }))
    }

    /// Read every remaining TLV record. A truncated trailing record is an error.
    pub fn tlvs(&mut self) -> Result<Vec<Tlv<'a>>> {
        let mut out = Vec::new();
        while let Some(t) = self.tlv()? {
            out.push(t);
        }
        Ok(out)
    }
}

/// A single-value field decoder that rejects trailing bytes.
fn exact<'a>(payload: &'a [u8]) -> Reader<'a> {
    Reader::new(payload)
}

pub fn value_str<'a>(payload: &'a [u8], field: &'static str) -> Result<&'a str> {
    let mut r = exact(payload);
    let s = r.string().map_err(|_| FormatError::InvalidUtf8(field))?;
    if !r.is_empty() {
        return Err(FormatError::TrailingBytes(field));
    }
    Ok(s)
}

pub fn value_u16(payload: &[u8], field: &'static str) -> Result<u16> {
    if payload.len() != 2 {
        return Err(FormatError::FieldSize {
            field,
            expected: 2,
            actual: payload.len(),
        });
    }
    Ok(u16::from_le_bytes([payload[0], payload[1]]))
}

pub fn value_u32(payload: &[u8], field: &'static str) -> Result<u32> {
    if payload.len() != 4 {
        return Err(FormatError::FieldSize {
            field,
            expected: 4,
            actual: payload.len(),
        });
    }
    Ok(u32::from_le_bytes([
        payload[0], payload[1], payload[2], payload[3],
    ]))
}

pub fn value_u64(payload: &[u8], field: &'static str) -> Result<u64> {
    if payload.len() != 8 {
        return Err(FormatError::FieldSize {
            field,
            expected: 8,
            actual: payload.len(),
        });
    }
    Ok(u64::from_le_bytes([
        payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], payload[6],
        payload[7],
    ]))
}

pub fn value_f32(payload: &[u8], field: &'static str) -> Result<f32> {
    let v = f32::from_bits(value_u32(payload, field)?);
    if !v.is_finite() {
        return Err(FormatError::NonFinite(field));
    }
    Ok(v)
}

/// Look up a TLV by tag in a flat field list. Duplicate tags are an error.
/// Records with a version other than 1 are skipped (forward compatibility).
pub fn find<'a>(fields: &[Tlv<'a>], tag: u16, field: &'static str) -> Result<Option<&'a [u8]>> {
    let mut found = None;
    for f in fields {
        if f.tag == tag && f.version == 1 {
            if found.is_some() {
                return Err(FormatError::DuplicateField(field));
            }
            found = Some(f.payload);
        }
    }
    Ok(found)
}

pub fn require<'a>(fields: &[Tlv<'a>], tag: u16, field: &'static str) -> Result<&'a [u8]> {
    find(fields, tag, field)?.ok_or(FormatError::MissingField(field))
}

pub fn field_str<'a>(fields: &[Tlv<'a>], tag: u16, field: &'static str) -> Result<Option<&'a str>> {
    match find(fields, tag, field)? {
        Some(p) => Ok(Some(value_str(p, field)?)),
        None => Ok(None),
    }
}

pub fn req_str<'a>(fields: &[Tlv<'a>], tag: u16, field: &'static str) -> Result<&'a str> {
    value_str(require(fields, tag, field)?, field)
}

pub fn field_u16(fields: &[Tlv<'_>], tag: u16, field: &'static str) -> Result<Option<u16>> {
    match find(fields, tag, field)? {
        Some(p) => Ok(Some(value_u16(p, field)?)),
        None => Ok(None),
    }
}

pub fn req_u16(fields: &[Tlv<'_>], tag: u16, field: &'static str) -> Result<u16> {
    value_u16(require(fields, tag, field)?, field)
}

pub fn field_u32(fields: &[Tlv<'_>], tag: u16, field: &'static str) -> Result<Option<u32>> {
    match find(fields, tag, field)? {
        Some(p) => Ok(Some(value_u32(p, field)?)),
        None => Ok(None),
    }
}

pub fn req_u32(fields: &[Tlv<'_>], tag: u16, field: &'static str) -> Result<u32> {
    value_u32(require(fields, tag, field)?, field)
}

pub fn field_u64(fields: &[Tlv<'_>], tag: u16, field: &'static str) -> Result<Option<u64>> {
    match find(fields, tag, field)? {
        Some(p) => Ok(Some(value_u64(p, field)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_bounds_are_checked() {
        let mut r = Reader::new(&[1, 0, 2]);
        assert_eq!(r.u16().unwrap(), 1);
        assert_eq!(r.remaining(), 1);
        assert!(matches!(
            r.u16(),
            Err(FormatError::Truncated {
                offset: 2,
                needed: 1
            })
        ));
    }

    #[test]
    fn tlv_round_trip() {
        let mut buf = Vec::new();
        put_tlv1(&mut buf, 7, b"hello");
        put_tlv(&mut buf, 9, 2, b"future");
        let mut r = Reader::new(&buf);
        let first = r.tlv().unwrap().unwrap();
        assert_eq!(
            (first.tag, first.version, first.payload),
            (7, 1, &b"hello"[..])
        );
        let second = r.tlv().unwrap().unwrap();
        assert_eq!((second.tag, second.version), (9, 2));
        assert!(r.tlv().unwrap().is_none());
    }

    #[test]
    fn length_prefix_overrun_is_truncated() {
        let mut bad = Vec::new();
        bad.extend_from_slice(&100u32.to_le_bytes());
        bad.extend_from_slice(b"short");
        assert!(matches!(
            Reader::new(&bad).string(),
            Err(FormatError::Truncated { .. })
        ));
    }
}
