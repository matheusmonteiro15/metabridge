"""Zero-dependency Little-Endian binary reader and writer for MBP/1."""

from std.memory import bitcast


struct ByteWriter(Movable):
    var buf: List[UInt8]

    def __init__(out self, capacity: Int = 256):
        self.buf = List[UInt8](capacity=capacity)

    def write_u8(mut self, v: UInt8):
        self.buf.append(v)

    def write_bool(mut self, v: Bool):
        self.buf.append(UInt8(1) if v else UInt8(0))

    def write_u16(mut self, v: UInt16):
        self.buf.append(UInt8(v & 0xFF))
        self.buf.append(UInt8((v >> 8) & 0xFF))

    def write_u32(mut self, v: UInt32):
        self.buf.append(UInt8(v & 0xFF))
        self.buf.append(UInt8((v >> 8) & 0xFF))
        self.buf.append(UInt8((v >> 16) & 0xFF))
        self.buf.append(UInt8((v >> 24) & 0xFF))

    def write_i32(mut self, v: Int32):
        self.write_u32(bitcast[DType.uint32, 1](v))

    def write_u64(mut self, v: UInt64):
        self.buf.append(UInt8(v & 0xFF))
        self.buf.append(UInt8((v >> 8) & 0xFF))
        self.buf.append(UInt8((v >> 16) & 0xFF))
        self.buf.append(UInt8((v >> 24) & 0xFF))
        self.buf.append(UInt8((v >> 32) & 0xFF))
        self.buf.append(UInt8((v >> 40) & 0xFF))
        self.buf.append(UInt8((v >> 48) & 0xFF))
        self.buf.append(UInt8((v >> 56) & 0xFF))

    def write_i64(mut self, v: Int64):
        self.write_u64(bitcast[DType.uint64, 1](v))

    def write_f64(mut self, v: Float64):
        self.write_u64(bitcast[DType.uint64, 1](v))

    def write_str(mut self, s: String) raises:
        var bytes = s.as_bytes()
        var n = len(bytes)
        if n > 65535:
            raise Error("string length exceeds u16::MAX")
        self.write_u16(UInt16(n))
        for i in range(n):
            self.buf.append(bytes[i])

    def write_bytes(mut self, data: List[UInt8]):
        for i in range(len(data)):
            self.buf.append(data[i])

    def take_bytes(deinit self) -> List[UInt8]:
        return self.buf^


struct ByteReader(Movable):
    var data: List[UInt8]
    var pos: Int

    def __init__(out self, var data: List[UInt8]):
        self.data = data^
        self.pos = 0

    def remaining(self) -> Int:
        return len(self.data) - self.pos

    def _ensure(self, n: Int) raises:
        if self.remaining() < n:
            raise Error(
                "unexpected EOF: needed "
                + String(n)
                + " bytes, remaining "
                + String(self.remaining())
            )

    def read_u8(mut self) raises -> UInt8:
        self._ensure(1)
        var v = self.data[self.pos]
        self.pos += 1
        return v

    def read_bool(mut self) raises -> Bool:
        return self.read_u8() != 0

    def read_u16(mut self) raises -> UInt16:
        self._ensure(2)
        var b0 = UInt16(self.data[self.pos])
        var b1 = UInt16(self.data[self.pos + 1])
        self.pos += 2
        return b0 | (b1 << 8)

    def read_u32(mut self) raises -> UInt32:
        self._ensure(4)
        var p = self.pos
        var v = (
            UInt32(self.data[p])
            | (UInt32(self.data[p + 1]) << 8)
            | (UInt32(self.data[p + 2]) << 16)
            | (UInt32(self.data[p + 3]) << 24)
        )
        self.pos += 4
        return v

    def read_i32(mut self) raises -> Int32:
        return bitcast[DType.int32, 1](self.read_u32())

    def read_u64(mut self) raises -> UInt64:
        self._ensure(8)
        var p = self.pos
        var v = (
            UInt64(self.data[p])
            | (UInt64(self.data[p + 1]) << 8)
            | (UInt64(self.data[p + 2]) << 16)
            | (UInt64(self.data[p + 3]) << 24)
            | (UInt64(self.data[p + 4]) << 32)
            | (UInt64(self.data[p + 5]) << 40)
            | (UInt64(self.data[p + 6]) << 48)
            | (UInt64(self.data[p + 7]) << 56)
        )
        self.pos += 8
        return v

    def read_i64(mut self) raises -> Int64:
        return bitcast[DType.int64, 1](self.read_u64())

    def read_f64(mut self) raises -> Float64:
        return bitcast[DType.float64, 1](self.read_u64())

    def read_str(mut self) raises -> String:
        var n = Int(self.read_u16())
        self._ensure(n)
        if n == 0:
            return String("")
        var slice_bytes = List[UInt8](capacity=n)
        for i in range(n):
            slice_bytes.append(self.data[self.pos + i])
        self.pos += n
        return String(unsafe_from_utf8=Span(slice_bytes))

    def read_i64_list(mut self, count: Int) raises -> List[Int64]:
        self._ensure(count * 8)
        var out = List[Int64](capacity=count)
        for _ in range(count):
            out.append(self.read_i64())
        return out^

    def read_f64_list(mut self, count: Int) raises -> List[Float64]:
        self._ensure(count * 8)
        var out = List[Float64](capacity=count)
        for _ in range(count):
            out.append(self.read_f64())
        return out^

    def read_i32_list(mut self, count: Int) raises -> List[Int32]:
        self._ensure(count * 4)
        var out = List[Int32](capacity=count)
        for _ in range(count):
            out.append(self.read_i32())
        return out^
