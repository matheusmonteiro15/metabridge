use crate::error::ProtocolError;

/// Trait for encoding protocol structures into Little-Endian binary payloads.
pub trait Encode {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError>;

    fn to_bytes(&self) -> Result<Vec<u8>, ProtocolError> {
        let mut w = BufWriter::new();
        self.encode(&mut w)?;
        Ok(w.into_inner())
    }
}

/// Trait for decoding protocol structures from Little-Endian binary payloads.
pub trait Decode: Sized {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError>;

    fn from_bytes(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = BufReader::new(bytes);
        Self::decode(&mut r)
    }
}

/// Little-Endian binary writer backed by `Vec<u8>`.
#[derive(Debug, Default)]
pub struct BufWriter {
    buf: Vec<u8>,
}

impl BufWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn into_inner(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn write_bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    pub fn write_u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn write_str(&mut self, s: &str) -> Result<(), ProtocolError> {
        let len =
            u16::try_from(s.len()).map_err(|_| ProtocolError::StringTooLong { len: s.len() })?;
        self.write_u16(len);
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }

    pub fn write_i64_slice(&mut self, slice: &[i64]) {
        self.buf.reserve(slice.len() * 8);
        for &v in slice {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub fn write_f64_slice(&mut self, slice: &[f64]) {
        self.buf.reserve(slice.len() * 8);
        for &v in slice {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub fn write_i32_slice(&mut self, slice: &[i32]) {
        self.buf.reserve(slice.len() * 4);
        for &v in slice {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// Bounds-checked Little-Endian binary reader over a byte slice.
#[derive(Debug, Clone)]
pub struct BufReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BufReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        let rem = self.remaining();
        if rem < n {
            return Err(ProtocolError::UnexpectedEof {
                needed: n,
                remaining: rem,
            });
        }
        let slice = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    pub fn read_bool(&mut self) -> Result<bool, ProtocolError> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_u16(&mut self) -> Result<u16, ProtocolError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, ProtocolError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Result<u64, ProtocolError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_i32(&mut self) -> Result<i32, ProtocolError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i64(&mut self) -> Result<i64, ProtocolError> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_f64(&mut self) -> Result<f64, ProtocolError> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_str(&mut self) -> Result<String, ProtocolError> {
        let len = self.read_u16()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(ToOwned::to_owned)
            .map_err(|_| ProtocolError::InvalidUtf8)
    }

    pub fn read_i64_vec(&mut self, count: usize) -> Result<Vec<i64>, ProtocolError> {
        let byte_len = count.checked_mul(8).ok_or(ProtocolError::UnexpectedEof {
            needed: usize::MAX,
            remaining: self.remaining(),
        })?;
        let bytes = self.take(byte_len)?;
        let (chunks, _) = bytes.as_chunks::<8>();
        let mut out = Vec::with_capacity(count);
        for &chunk in chunks {
            out.push(i64::from_le_bytes(chunk));
        }
        Ok(out)
    }

    pub fn read_f64_vec(&mut self, count: usize) -> Result<Vec<f64>, ProtocolError> {
        let byte_len = count.checked_mul(8).ok_or(ProtocolError::UnexpectedEof {
            needed: usize::MAX,
            remaining: self.remaining(),
        })?;
        let bytes = self.take(byte_len)?;
        let (chunks, _) = bytes.as_chunks::<8>();
        let mut out = Vec::with_capacity(count);
        for &chunk in chunks {
            out.push(f64::from_le_bytes(chunk));
        }
        Ok(out)
    }

    pub fn read_i32_vec(&mut self, count: usize) -> Result<Vec<i32>, ProtocolError> {
        let byte_len = count.checked_mul(4).ok_or(ProtocolError::UnexpectedEof {
            needed: usize::MAX,
            remaining: self.remaining(),
        })?;
        let bytes = self.take(byte_len)?;
        let (chunks, _) = bytes.as_chunks::<4>();
        let mut out = Vec::with_capacity(count);
        for &chunk in chunks {
            out.push(i32::from_le_bytes(chunk));
        }
        Ok(out)
    }
}
