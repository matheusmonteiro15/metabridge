//+------------------------------------------------------------------+
//| MetaBridgeCodec.mqh                                              |
//| Little-Endian binary reader/writer over uchar[] for MQL4 & MQL5  |
//| License: MIT OR Apache-2.0                                       |
//+------------------------------------------------------------------+
#property strict

#ifndef __METABRIDGE_CODEC_MQH__
#define __METABRIDGE_CODEC_MQH__

union MB_Float64Bits
{
   double f;
   ulong  u;
};

//+------------------------------------------------------------------+
//| Bounds-checked Little-Endian binary reader                       |
//+------------------------------------------------------------------+
class CMBReader
{
private:
   int m_pos;
   int m_len;
   bool m_failed;

public:
   CMBReader() : m_pos(0), m_len(0), m_failed(false) {}

   void Reset(const int len)
   {
      m_pos = 0;
      m_len = len;
      m_failed = false;
   }

   bool Failed() const { return m_failed; }
   int  Remaining() const { return m_len - m_pos; }

   uchar ReadU8(const uchar &buf[])
   {
      if(m_pos + 1 > m_len) { m_failed = true; return 0; }
      return buf[m_pos++];
   }

   bool ReadBool(const uchar &buf[])
   {
      return ReadU8(buf) != 0;
   }

   ushort ReadU16(const uchar &buf[])
   {
      if(m_pos + 2 > m_len) { m_failed = true; return 0; }
      ushort v = (ushort)((uint)buf[m_pos] | ((uint)buf[m_pos + 1] << 8));
      m_pos += 2;
      return v;
   }

   uint ReadU32(const uchar &buf[])
   {
      if(m_pos + 4 > m_len) { m_failed = true; return 0; }
      uint v = ((uint)buf[m_pos])
             | ((uint)buf[m_pos + 1] << 8)
             | ((uint)buf[m_pos + 2] << 16)
             | ((uint)buf[m_pos + 3] << 24);
      m_pos += 4;
      return v;
   }

   int ReadI32(const uchar &buf[])
   {
      return (int)ReadU32(buf);
   }

   ulong ReadU64(const uchar &buf[])
   {
      if(m_pos + 8 > m_len) { m_failed = true; return 0; }
      ulong v = ((ulong)buf[m_pos])
              | ((ulong)buf[m_pos + 1] << 8)
              | ((ulong)buf[m_pos + 2] << 16)
              | ((ulong)buf[m_pos + 3] << 24)
              | ((ulong)buf[m_pos + 4] << 32)
              | ((ulong)buf[m_pos + 5] << 40)
              | ((ulong)buf[m_pos + 6] << 48)
              | ((ulong)buf[m_pos + 7] << 56);
      m_pos += 8;
      return v;
   }

   long ReadI64(const uchar &buf[])
   {
      return (long)ReadU64(buf);
   }

   double ReadF64(const uchar &buf[])
   {
      MB_Float64Bits conv;
      conv.u = ReadU64(buf);
      return conv.f;
   }

   string ReadStr(const uchar &buf[])
   {
      int len = (int)ReadU16(buf);
      if(m_failed) return "";
      if(m_pos + len > m_len) { m_failed = true; return ""; }
      if(len == 0) return "";
      string s = CharArrayToString(buf, m_pos, len, CP_UTF8);
      m_pos += len;
      return s;
   }
};

//+------------------------------------------------------------------+
//| Growable Little-Endian binary writer                             |
//+------------------------------------------------------------------+
class CMBWriter
{
private:
   uchar m_buf[];
   int   m_len;

   void Ensure(const int extra)
   {
      int needed = m_len + extra;
      int cap = ArraySize(m_buf);
      if(needed > cap)
      {
         int new_cap = MathMax(needed, MathMax(cap * 2, 1024));
         ArrayResize(m_buf, new_cap);
      }
   }

public:
   CMBWriter() : m_len(0) { ArrayResize(m_buf, 4096); }

   void Reset() { m_len = 0; }
   int  Length() const { return m_len; }

   void WriteU8(const uchar v)
   {
      Ensure(1);
      m_buf[m_len++] = v;
   }

   void WriteBool(const bool v)
   {
      WriteU8((uchar)(v ? 1 : 0));
   }

   void WriteU16(const ushort v)
   {
      Ensure(2);
      m_buf[m_len++] = (uchar)(v & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 8) & 0xFF);
   }

   void WriteU32(const uint v)
   {
      Ensure(4);
      m_buf[m_len++] = (uchar)(v & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 8) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 16) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 24) & 0xFF);
   }

   void WriteI32(const int v)
   {
      WriteU32((uint)v);
   }

   void WriteU64(const ulong v)
   {
      Ensure(8);
      m_buf[m_len++] = (uchar)(v & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 8) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 16) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 24) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 32) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 40) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 48) & 0xFF);
      m_buf[m_len++] = (uchar)((v >> 56) & 0xFF);
   }

   void WriteI64(const long v)
   {
      WriteU64((ulong)v);
   }

   void WriteF64(const double v)
   {
      MB_Float64Bits conv;
      conv.f = v;
      WriteU64(conv.u);
   }

   void WriteStr(const string s)
   {
      if(StringLen(s) == 0)
      {
         WriteU16(0);
         return;
      }
      uchar tmp[];
      int n = StringToCharArray(s, tmp, 0, WHOLE_ARRAY, CP_UTF8);
      if(n > 0 && tmp[n - 1] == 0) n--;
      if(n < 0) n = 0;
      if(n > 65535) n = 65535;
      WriteU16((ushort)n);
      if(n > 0)
      {
         Ensure(n);
         ArrayCopy(m_buf, tmp, m_len, 0, n);
         m_len += n;
      }
   }

   int SendReply(const uint req_id, const ushort opcode)
   {
      return bridge_send_reply(req_id, opcode, m_buf, m_len);
   }
};

#endif // __METABRIDGE_CODEC_MQH__
