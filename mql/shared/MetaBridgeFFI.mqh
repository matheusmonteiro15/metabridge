//+------------------------------------------------------------------+
//| MetaBridgeFFI.mqh                                                |
//| Shared FFI import declarations for MT5 (x64) and MT4 (x86)       |
//| License: MIT OR Apache-2.0                                       |
//+------------------------------------------------------------------+
#property strict

#ifndef __METABRIDGE_FFI_MQH__
#define __METABRIDGE_FFI_MQH__

// FFI status / error codes returned by metabridge-dll
#define MB_STATUS_OK                0
#define MB_STATUS_HAS_CMD           1
#define MB_ERR_ALREADY_STARTED     -1
#define MB_ERR_NOT_STARTED         -2
#define MB_ERR_BIND_FAILED         -3
#define MB_ERR_INVALID_ARG         -4
#define MB_ERR_BUFFER_TOO_SMALL    -5
#define MB_ERR_QUEUE_FULL          -6
#define MB_ERR_IO_INIT             -7
#define MB_ERR_PANIC              -99

// Protocol v1 opcodes
#define MB_OP_HANDSHAKE          0x0001
#define MB_OP_PING               0x0002
#define MB_OP_GET_ACCOUNT_INFO   0x0100
#define MB_OP_GET_TERMINAL_INFO  0x0101
#define MB_OP_GET_SYMBOL_INFO    0x0200
#define MB_OP_GET_LAST_TICK      0x0201
#define MB_OP_COPY_RATES         0x0202
#define MB_OP_SUBSCRIBE_TICKS    0x0203
#define MB_OP_TICK_EVENT         0x0210
#define MB_OP_GET_POSITIONS      0x0300
#define MB_OP_GET_PENDING_ORDERS 0x0301
#define MB_OP_SEND_ORDER         0x0302
#define MB_OP_MODIFY_ORDER       0x0303
#define MB_OP_CLOSE_POSITION     0x0304
#define MB_OP_CANCEL_ORDER       0x0305

// Standardized wire ErrorCode values
#define MB_EC_AUTH_FAILED             1
#define MB_EC_UNSUPPORTED_OPCODE      2
#define MB_EC_UNSUPPORTED_ON_PLATFORM 3
#define MB_EC_INVALID_PAYLOAD         4
#define MB_EC_BROKER_REJECTED         5
#define MB_EC_INTERNAL                6
#define MB_EC_NOT_CONNECTED           7
#define MB_EC_BUSY                    8
#define MB_EC_TIMEOUT                 9
#define MB_EC_SYMBOL_NOT_FOUND       10

// Capability flags
#define MB_CAP_SUPPORTS_BOOK_DEPTH   1
#define MB_CAP_SUPPORTS_REAL_VOLUME  2
#define MB_CAP_SUPPORTS_MILLIS_TICKS 4

// Platform IDs
#define MB_PLATFORM_MT4 4
#define MB_PLATFORM_MT5 5

// Margin modes
#define MB_MARGIN_UNKNOWN 0
#define MB_MARGIN_HEDGING 1
#define MB_MARGIN_NETTING 2

// Order side & type constants
#define MB_SIDE_BUY  0
#define MB_SIDE_SELL 1

#define MB_ORDERTYPE_MARKET    0
#define MB_ORDERTYPE_LIMIT     1
#define MB_ORDERTYPE_STOP      2
#define MB_ORDERTYPE_STOPLIMIT 3

#ifdef __MQL5__
#import "metabridge_x64.dll"
#else
#import "metabridge_x86.dll"
#endif
   int  bridge_start(const uchar &host_utf8[], int host_len, ushort port,
                     const uchar &token_utf8[], int token_len,
                     uchar platform_id, uchar margin_mode,
                     uint terminal_build, uint capabilities_flags);
   int  bridge_stop();
   int  bridge_is_running();
   int  bridge_bound_port();
   int  bridge_client_count();
   int  bridge_set_high_res_timer(int enable);
   int  bridge_poll_cmd(uint &out_req_id, ushort &out_opcode,
                        uchar &out_buf[], int out_cap, int &out_payload_len);
   int  bridge_poll_cmd_wait(uint &out_req_id, ushort &out_opcode,
                             uchar &out_buf[], int out_cap, int &out_payload_len,
                             uint timeout_us);
   int  bridge_send_reply(uint req_id, ushort opcode, const uchar &payload[], int payload_len);
   int  bridge_send_error(uint req_id, ushort opcode, int error_code, int broker_retcode,
                          const uchar &msg_utf8[], int msg_len);
   int  bridge_reply_rates(uint req_id, const datetime &times[], const double &opens[],
                           const double &highs[], const double &lows[], const double &closes[],
                           const long &tick_vols[], const int &spreads[],
                           int count, int times_are_msc);
   int  bridge_push_tick(const uchar &symbol_utf8[], int symbol_len,
                         long time_msc, double bid, double ask, double last,
                         ulong volume, uint flags);
   uint bridge_subscriptions_version();
   int  bridge_get_subscribed_symbols(uchar &out_buf[], int out_cap);
#import

int MB_StringToUtf8(const string text, uchar &out[])
{
   if(StringLen(text) == 0)
   {
      ArrayResize(out, 1);
      out[0] = 0;
      return 0;
   }
   int copied = StringToCharArray(text, out, 0, WHOLE_ARRAY, CP_UTF8);
   if(copied <= 0) return 0;
   if(out[copied - 1] == 0) return copied - 1;
   return copied;
}

void MB_ReplyError(const uint req_id, const ushort opcode, const int err_code,
                   const int broker_retcode, const string message)
{
   uchar msg_bytes[];
   int msg_len = MB_StringToUtf8(message, msg_bytes);
   bridge_send_error(req_id, opcode, err_code, broker_retcode, msg_bytes, msg_len);
}

#endif // __METABRIDGE_FFI_MQH__
