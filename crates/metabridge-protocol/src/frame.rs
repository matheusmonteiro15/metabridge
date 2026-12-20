use crate::error::ProtocolError;
use crate::opcodes::Opcode;

/// Wire magic bytes (`"MT"` in ASCII).
pub const MAGIC: [u8; 2] = *b"MT";

/// Current binary protocol version.
pub const PROTOCOL_VERSION: u8 = 1;

/// Fixed 16-byte frame header length (naturally aligned for SIMD/fast copies).
pub const HEADER_LEN: usize = 16;

/// Default maximum allowed payload size (16 MiB).
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024;

/// Header flag indicating the server is MetaTrader 5 (clear = MT4).
pub const FLAG_IS_MT5: u16 = 0x0001;

/// Discriminator for frame direction and semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Request = 1,
    Response = 2,
    Event = 3,
    Heartbeat = 4,
    Error = 5,
}

impl MsgType {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            1 => Ok(Self::Request),
            2 => Ok(Self::Response),
            3 => Ok(Self::Event),
            4 => Ok(Self::Heartbeat),
            5 => Ok(Self::Error),
            other => Err(ProtocolError::InvalidMsgType(other)),
        }
    }
}

/// 16-byte Little-Endian frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: u8,
    pub msg_type: MsgType,
    pub opcode: Opcode,
    pub flags: u16,
    pub request_id: u32,
    pub payload_len: u32,
}

impl FrameHeader {
    pub fn encode_bytes(&self) -> [u8; HEADER_LEN] {
        let mut out = [0u8; HEADER_LEN];
        out[0..2].copy_from_slice(&MAGIC);
        out[2] = self.version;
        out[3] = self.msg_type as u8;
        out[4..6].copy_from_slice(&self.opcode.as_u16().to_le_bytes());
        out[6..8].copy_from_slice(&self.flags.to_le_bytes());
        out[8..12].copy_from_slice(&self.request_id.to_le_bytes());
        out[12..16].copy_from_slice(&self.payload_len.to_le_bytes());
        out
    }

    pub fn decode_bytes(bytes: &[u8; HEADER_LEN]) -> Result<Self, ProtocolError> {
        let magic = [bytes[0], bytes[1]];
        if magic != MAGIC {
            return Err(ProtocolError::InvalidMagic(magic));
        }
        let version = bytes[2];
        if version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(version));
        }
        let msg_type = MsgType::from_u8(bytes[3])?;
        let raw_opcode = u16::from_le_bytes([bytes[4], bytes[5]]);
        let opcode = Opcode::from_u16(raw_opcode)?;
        let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
        let request_id = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let payload_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        if (payload_len as usize) > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge {
                len: payload_len as usize,
                max: MAX_PAYLOAD_LEN,
            });
        }
        Ok(Self {
            version,
            msg_type,
            opcode,
            flags,
            request_id,
            payload_len,
        })
    }
}

/// Complete decoded protocol frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub header: FrameHeader,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(
        msg_type: MsgType,
        opcode: Opcode,
        flags: u16,
        request_id: u32,
        payload: Vec<u8>,
    ) -> Result<Self, ProtocolError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge {
                len: payload.len(),
                max: MAX_PAYLOAD_LEN,
            });
        }
        Ok(Self {
            header: FrameHeader {
                version: PROTOCOL_VERSION,
                msg_type,
                opcode,
                flags,
                request_id,
                payload_len: payload.len() as u32,
            },
            payload,
        })
    }

    pub fn encode_into(&self, dst: &mut Vec<u8>) {
        dst.reserve(HEADER_LEN + self.payload.len());
        let mut hdr = self.header;
        hdr.payload_len = self.payload.len() as u32;
        dst.extend_from_slice(&hdr.encode_bytes());
        dst.extend_from_slice(&self.payload);
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        self.encode_into(&mut out);
        out
    }
}

/// Incremental streaming frame decoder safe against TCP fragmentation and coalescing.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    read_pos: usize,
    max_payload_len: usize,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::with_max_payload(MAX_PAYLOAD_LEN)
    }

    pub fn with_max_payload(max_payload_len: usize) -> Self {
        Self {
            buf: Vec::with_capacity(4096),
            read_pos: 0,
            max_payload_len,
        }
    }

    /// Appends raw bytes read from a TCP socket into the internal accumulation buffer.
    pub fn push_bytes(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        if self.read_pos == self.buf.len() {
            self.buf.clear();
            self.read_pos = 0;
        }
        self.buf.extend_from_slice(data);
    }

    /// Number of unparsed bytes currently buffered.
    pub fn buffered_len(&self) -> usize {
        self.buf.len().saturating_sub(self.read_pos)
    }

    /// Attempts to decode the next complete frame from buffered bytes.
    ///
    /// Returns `Ok(None)` when more bytes are needed from the socket.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, ProtocolError> {
        let available = self.buffered_len();
        if available < HEADER_LEN {
            return Ok(None);
        }

        let header_slice: [u8; HEADER_LEN] = self.buf[self.read_pos..self.read_pos + HEADER_LEN]
            .try_into()
            .expect("slice length checked to be HEADER_LEN");
        let header = FrameHeader::decode_bytes(&header_slice)?;

        let payload_len = header.payload_len as usize;
        if payload_len > self.max_payload_len {
            return Err(ProtocolError::PayloadTooLarge {
                len: payload_len,
                max: self.max_payload_len,
            });
        }

        let total_len = HEADER_LEN + payload_len;
        if available < total_len {
            return Ok(None);
        }

        let payload_start = self.read_pos + HEADER_LEN;
        let payload_end = self.read_pos + total_len;
        let payload = self.buf[payload_start..payload_end].to_vec();
        self.read_pos = payload_end;

        // Compact once consumed or when dead prefix exceeds 8 KiB.
        if self.read_pos == self.buf.len() {
            self.buf.clear();
            self.read_pos = 0;
        } else if self.read_pos >= 8192 {
            self.buf.drain(..self.read_pos);
            self.read_pos = 0;
        }

        Ok(Some(Frame { header, payload }))
    }
}
