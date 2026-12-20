"""Native POSIX TCP socket over Mojo std.ffi (libc) — zero Python, zero GIL.

Structured with a clean OS transport boundary so Phase 3 native WinSock2
(`ws2_32.dll`) bindings can plug directly into this module.
"""

from std.ffi import external_call, c_int, c_uint, c_ulong, c_size_t, c_ssize_t
from std.sys.info import CompilationTarget


comptime AF_INET: c_int = 2
comptime SOCK_STREAM: c_int = 1
comptime IPPROTO_TCP: c_int = 6
comptime TCP_NODELAY: c_int = 1
comptime POLLIN: Int16 = 0x0001
comptime POLLERR: Int16 = 0x0008
comptime POLLHUP: Int16 = 0x0010


struct PollFd(Copyable, Movable):
    """Exact ABI match for POSIX `struct pollfd` (8 bytes on Linux/macOS)."""

    var fd: Int32
    var events: Int16
    var revents: Int16

    def __init__(out self, fd: Int32, events: Int16):
        self.fd = fd
        self.events = events
        self.revents = 0


def _parse_ipv4(host: String) raises -> SIMD[DType.uint8, 4]:
    var normalized = String("127.0.0.1") if host == "localhost" else host
    var bytes = normalized.as_bytes()
    var octets = SIMD[DType.uint8, 4](0)
    var part = 0
    var acc = 0
    var digits = 0

    for i in range(len(bytes)):
        var b = bytes[i]
        if b == UInt8(ord(".")):
            if digits == 0 or part >= 3 or acc > 255:
                raise Error("invalid IPv4 address: " + host)
            octets[part] = UInt8(acc)
            part += 1
            acc = 0
            digits = 0
        elif b >= UInt8(ord("0")) and b <= UInt8(ord("9")):
            acc = acc * 10 + Int(b - UInt8(ord("0")))
            digits += 1
            if acc > 255:
                raise Error("IPv4 octet out of range: " + host)
        else:
            raise Error("unsupported host format (expected IPv4 or localhost): " + host)

    if digits == 0 or part != 3 or acc > 255:
        raise Error("invalid IPv4 address: " + host)
    octets[3] = UInt8(acc)
    return octets


struct TcpSocket(Movable):
    """RAII-owned native POSIX TCP stream socket with TCP_NODELAY and poll() timeouts."""

    var fd: c_int

    def __init__(out self, fd: c_int):
        self.fd = fd

    def __deinit__(deinit self):
        if self.fd >= 0:
            _ = external_call["close", c_int](self.fd)

    def close(mut self):
        if self.fd >= 0:
            _ = external_call["close", c_int](self.fd)
            self.fd = -1

    @staticmethod
    def connect(host: String, port: Int) raises -> TcpSocket:
        if port <= 0 or port > 65535:
            raise Error("invalid TCP port: " + String(port))

        var octets = _parse_ipv4(host)
        var fd = external_call["socket", c_int](AF_INET, SOCK_STREAM, c_int(0))
        if fd < 0:
            raise Error("POSIX socket() failed")

        # Disable Nagle algorithm for sub-millisecond RPC latency.
        var nodelay = c_int(1)
        _ = external_call["setsockopt", c_int](
            fd, IPPROTO_TCP, TCP_NODELAY, Pointer(to=nodelay), c_uint(4)
        )

        # Build 16-byte `struct sockaddr_in` (handles Linux vs macOS sin_len layout).
        var addr = SIMD[DType.uint8, 16](0)
        comptime if CompilationTarget.is_macos():
            addr[0] = UInt8(16)  # sin_len
            addr[1] = UInt8(2)   # sin_family = AF_INET
        else:
            addr[0] = UInt8(2)   # sin_family LE low byte = AF_INET
            addr[1] = UInt8(0)

        # Network byte order (Big-Endian) port
        addr[2] = UInt8((port >> 8) & 0xFF)
        addr[3] = UInt8(port & 0xFF)

        # IPv4 octets in network byte order
        addr[4] = octets[0]
        addr[5] = octets[1]
        addr[6] = octets[2]
        addr[7] = octets[3]

        var rc = external_call["connect", c_int](fd, Pointer(to=addr), c_uint(16))
        if rc != 0:
            _ = external_call["close", c_int](fd)
            raise Error("TCP connect(" + host + ":" + String(port) + ") failed (rc=" + String(rc) + ")")

        return TcpSocket(fd)

    def poll_readable(self, timeout_ms: Int) raises -> Bool:
        """Waits up to `timeout_ms` for readable socket data using POSIX `poll()`."""
        if self.fd < 0:
            raise Error("socket is closed")
        var pfd = PollFd(Int32(self.fd), POLLIN)
        var rc = external_call["poll", c_int](
            Pointer(to=pfd), c_ulong(1), c_int(timeout_ms)
        )
        if rc < 0:
            raise Error("POSIX poll() failed")
        if rc == 0:
            return False
        if (pfd.revents & POLLERR) != 0:
            raise Error("TCP socket error reported by poll()")
        return (pfd.revents & (POLLIN | POLLHUP)) != 0

    def send_all(self, data: List[UInt8]) raises:
        """Writes all bytes in `data` handling partial writes."""
        if self.fd < 0:
            raise Error("socket is closed")
        var total = len(data)
        var sent = 0
        var base = data.unsafe_ptr()
        while sent < total:
            var remaining = total - sent
            var n = external_call["send", c_ssize_t](
                self.fd,
                base.unsafe_offset(sent),
                c_size_t(remaining),
                c_int(0),
            )
            if n <= 0:
                raise Error("TCP send() failed or peer closed connection")
            sent += Int(n)

    def recv_exact(self, n: Int, timeout_ms: Int = 10_000) raises -> List[UInt8]:
        """Reads exactly `n` bytes from the TCP stream, safe against fragmentation."""
        if self.fd < 0:
            raise Error("socket is closed")
        var out = List[UInt8](capacity=n)
        if n == 0:
            return out^

        # Pre-size buffer so libc recv() writes directly into contiguous storage (zero extra copy).
        for _ in range(n):
            out.append(UInt8(0))

        var received = 0
        var base = out.unsafe_ptr()
        while received < n:
            if timeout_ms >= 0:
                var ready = self.poll_readable(timeout_ms)
                if not ready:
                    raise Error("TCP recv timed out waiting for " + String(n - received) + " bytes")
            var got = external_call["recv", c_ssize_t](
                self.fd,
                base.unsafe_offset(received),
                c_size_t(n - received),
                c_int(0),
            )
            if got == 0:
                raise Error("TCP peer closed connection unexpectedly (EOF)")
            if got < 0:
                raise Error("TCP recv() failed")
            received += Int(got)

        return out^
