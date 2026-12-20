//+------------------------------------------------------------------+
//| MetaBridgeEA.mq5                                                 |
//| Thin MetaTrader 5 (64-bit) Expert Advisor for MetaBridge MBP/1   |
//| License: MIT OR Apache-2.0                                       |
//+------------------------------------------------------------------+
#property copyright "MetaBridge Contributors"
#property version   "1.00"
#property strict

#include <MetaBridge/MetaBridgeFFI.mqh>
#include <MetaBridge/MetaBridgeCodec.mqh>

input string InpBindHost     = "127.0.0.1"; // TCP listen host (127.0.0.1 recommended)
input ushort InpBindPort     = 5555;        // TCP listen port
input string InpAuthToken    = "";          // Optional pre-shared auth token
input int    InpTimerMs       = 1;           // Command/tick poll timer in milliseconds
input int    InpMaxCmdBatch   = 64;          // Max commands drained per OnTimer/OnTick
input bool   InpHighResTimer  = true;        // Request 1 ms Windows timer (timeBeginPeriod(1))
input int    InpEventWaitUs   = 800;         // Event-driven condvar wait per OnTimer (µs, 0=off)
input bool   InpShowComment   = true;        // Show live bridge status on chart

// Reusable buffers (allocated once in OnInit -> zero per-tick allocations)
uchar     g_poll_buf[];
uchar     g_sub_buf[];
CMBReader g_reader;
CMBWriter g_writer;

uint   g_sub_version = 0;
string g_sub_symbols[];
long   g_sub_last_msc[];
double g_sub_last_bid[];
double g_sub_last_ask[];
uint   g_last_ui_update = 0;

//+------------------------------------------------------------------+
//| Helpers                                                          |
//+------------------------------------------------------------------+
ENUM_TIMEFRAMES MapMinutesToMT5Period(const uint minutes)
{
   switch(minutes)
   {
      case 1:     return PERIOD_M1;
      case 2:     return PERIOD_M2;
      case 3:     return PERIOD_M3;
      case 4:     return PERIOD_M4;
      case 5:     return PERIOD_M5;
      case 6:     return PERIOD_M6;
      case 10:    return PERIOD_M10;
      case 12:    return PERIOD_M12;
      case 15:    return PERIOD_M15;
      case 20:    return PERIOD_M20;
      case 30:    return PERIOD_M30;
      case 60:    return PERIOD_H1;
      case 120:   return PERIOD_H2;
      case 180:   return PERIOD_H3;
      case 240:   return PERIOD_H4;
      case 360:   return PERIOD_H6;
      case 480:   return PERIOD_H8;
      case 720:   return PERIOD_H12;
      case 1440:  return PERIOD_D1;
      case 10080: return PERIOD_W1;
      case 43200: return PERIOD_MN1;
      default:    return PERIOD_CURRENT;
   }
}

ENUM_ORDER_TYPE_FILLING ResolveFillingMode(const string symbol)
{
   long filling = SymbolInfoInteger(symbol, SYMBOL_FILLING_MODE);
   if((filling & SYMBOL_FILLING_IOC) != 0) return ORDER_FILLING_IOC;
   if((filling & SYMBOL_FILLING_FOK) != 0) return ORDER_FILLING_FOK;
   return ORDER_FILLING_RETURN;
}

uchar ResolveMarginMode()
{
   ENUM_ACCOUNT_MARGIN_MODE mode = (ENUM_ACCOUNT_MARGIN_MODE)AccountInfoInteger(ACCOUNT_MARGIN_MODE);
   if(mode == ACCOUNT_MARGIN_MODE_RETAIL_HEDGING) return MB_MARGIN_HEDGING;
   if(mode == ACCOUNT_MARGIN_MODE_RETAIL_NETTING || mode == ACCOUNT_MARGIN_MODE_EXCHANGE)
      return MB_MARGIN_NETTING;
   return MB_MARGIN_UNKNOWN;
}

void WriteOrderResult(const ulong ticket, const ulong deal, const int retcode,
                      const double volume, const double price, const string comment)
{
   g_writer.Reset();
   g_writer.WriteU64(ticket);
   g_writer.WriteU64(deal);
   g_writer.WriteI32(retcode);
   g_writer.WriteF64(volume);
   g_writer.WriteF64(price);
   g_writer.WriteStr(comment);
}

void PushSymbolTickIfChanged(const int idx)
{
   string sym = g_sub_symbols[idx];
   MqlTick tick;
   if(!SymbolInfoTick(sym, tick)) return;

   if(tick.time_msc == g_sub_last_msc[idx]
      && tick.bid == g_sub_last_bid[idx]
      && tick.ask == g_sub_last_ask[idx])
      return;

   g_sub_last_msc[idx] = tick.time_msc;
   g_sub_last_bid[idx] = tick.bid;
   g_sub_last_ask[idx] = tick.ask;

   uchar sym_bytes[];
   int sym_len = MB_StringToUtf8(sym, sym_bytes);
   bridge_push_tick(sym_bytes, sym_len, tick.time_msc, tick.bid, tick.ask,
                    tick.last, tick.volume, (uint)tick.flags);
}

void SyncSubscriptions()
{
   uint ver = bridge_subscriptions_version();
   if(ver == g_sub_version) return;
   g_sub_version = ver;

   int n = bridge_get_subscribed_symbols(g_sub_buf, ArraySize(g_sub_buf));
   if(n <= 0)
   {
      ArrayResize(g_sub_symbols, 0);
      ArrayResize(g_sub_last_msc, 0);
      ArrayResize(g_sub_last_bid, 0);
      ArrayResize(g_sub_last_ask, 0);
      return;
   }

   string joined = CharArrayToString(g_sub_buf, 0, n, CP_UTF8);
   string parsed[];
   int count = StringSplit(joined, '\n', parsed);

   ArrayResize(g_sub_symbols, count);
   ArrayResize(g_sub_last_msc, count);
   ArrayResize(g_sub_last_bid, count);
   ArrayResize(g_sub_last_ask, count);

   for(int i = 0; i < count; i++)
   {
      g_sub_symbols[i] = parsed[i];
      g_sub_last_msc[i] = 0;
      g_sub_last_bid[i] = 0.0;
      g_sub_last_ask[i] = 0.0;
      SymbolSelect(parsed[i], true);
   }
}

//+------------------------------------------------------------------+
//| Command Handlers                                                 |
//+------------------------------------------------------------------+
void HandlePing(const uint req_id)
{
   long client_ts = g_reader.ReadI64(g_poll_buf);
   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_PING, MB_EC_INVALID_PAYLOAD, 0, "invalid ping payload");
      return;
   }
   g_writer.Reset();
   g_writer.WriteI64(client_ts);
   g_writer.WriteI64((long)TimeCurrent() * 1000000000);
   g_writer.SendReply(req_id, MB_OP_PING);
}

void HandleGetAccountInfo(const uint req_id)
{
   ENUM_ACCOUNT_TRADE_MODE tm = (ENUM_ACCOUNT_TRADE_MODE)AccountInfoInteger(ACCOUNT_TRADE_MODE);
   uchar trade_mode = (tm == ACCOUNT_TRADE_MODE_REAL) ? 2 : ((tm == ACCOUNT_TRADE_MODE_CONTEST) ? 1 : 0);

   g_writer.Reset();
   g_writer.WriteI64(AccountInfoInteger(ACCOUNT_LOGIN));
   g_writer.WriteI32((int)AccountInfoInteger(ACCOUNT_LEVERAGE));
   g_writer.WriteU8(trade_mode);
   g_writer.WriteU8(ResolveMarginMode());
   g_writer.WriteBool(AccountInfoInteger(ACCOUNT_TRADE_ALLOWED) != 0);
   g_writer.WriteF64(AccountInfoDouble(ACCOUNT_BALANCE));
   g_writer.WriteF64(AccountInfoDouble(ACCOUNT_EQUITY));
   g_writer.WriteF64(AccountInfoDouble(ACCOUNT_MARGIN));
   g_writer.WriteF64(AccountInfoDouble(ACCOUNT_MARGIN_FREE));
   g_writer.WriteF64(AccountInfoDouble(ACCOUNT_PROFIT));
   g_writer.WriteStr(AccountInfoString(ACCOUNT_CURRENCY));
   g_writer.WriteStr(AccountInfoString(ACCOUNT_SERVER));
   g_writer.WriteStr(AccountInfoString(ACCOUNT_COMPANY));
   g_writer.SendReply(req_id, MB_OP_GET_ACCOUNT_INFO);
}

void HandleGetTerminalInfo(const uint req_id)
{
   g_writer.Reset();
   g_writer.WriteU8(MB_PLATFORM_MT5);
   g_writer.WriteU32((uint)TerminalInfoInteger(TERMINAL_BUILD));
   g_writer.WriteBool(TerminalInfoInteger(TERMINAL_CONNECTED) != 0);
   g_writer.WriteBool(TerminalInfoInteger(TERMINAL_TRADE_ALLOWED) != 0);
   g_writer.WriteBool(TerminalInfoInteger(TERMINAL_DLLS_ALLOWED) != 0
                      || MQLInfoInteger(MQL_DLLS_ALLOWED) != 0);
   g_writer.WriteI32((int)TerminalInfoInteger(TERMINAL_PING_LAST));
   g_writer.WriteStr(TerminalInfoString(TERMINAL_NAME));
   g_writer.WriteStr(TerminalInfoString(TERMINAL_COMPANY));
   g_writer.SendReply(req_id, MB_OP_GET_TERMINAL_INFO);
}

void HandleGetSymbolInfo(const uint req_id)
{
   string sym = g_reader.ReadStr(g_poll_buf);
   if(g_reader.Failed() || !SymbolSelect(sym, true))
   {
      MB_ReplyError(req_id, MB_OP_GET_SYMBOL_INFO, MB_EC_SYMBOL_NOT_FOUND, GetLastError(),
                    "symbol not found: " + sym);
      return;
   }

   MqlTick tick;
   SymbolInfoTick(sym, tick);

   g_writer.Reset();
   g_writer.WriteStr(sym);
   g_writer.WriteI32((int)SymbolInfoInteger(sym, SYMBOL_DIGITS));
   g_writer.WriteI32((int)SymbolInfoInteger(sym, SYMBOL_SPREAD));
   g_writer.WriteI32((int)SymbolInfoInteger(sym, SYMBOL_TRADE_STOPS_LEVEL));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_POINT));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_TRADE_TICK_SIZE));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_TRADE_TICK_VALUE));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_TRADE_CONTRACT_SIZE));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_VOLUME_MIN));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_VOLUME_MAX));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_VOLUME_STEP));
   g_writer.WriteF64(tick.bid);
   g_writer.WriteF64(tick.ask);
   g_writer.WriteStr(SymbolInfoString(sym, SYMBOL_CURRENCY_BASE));
   g_writer.WriteStr(SymbolInfoString(sym, SYMBOL_CURRENCY_PROFIT));
   g_writer.SendReply(req_id, MB_OP_GET_SYMBOL_INFO);
}

void HandleGetLastTick(const uint req_id)
{
   string sym = g_reader.ReadStr(g_poll_buf);
   MqlTick tick;
   if(g_reader.Failed() || !SymbolSelect(sym, true) || !SymbolInfoTick(sym, tick))
   {
      MB_ReplyError(req_id, MB_OP_GET_LAST_TICK, MB_EC_SYMBOL_NOT_FOUND, GetLastError(),
                    "failed to read tick for: " + sym);
      return;
   }

   g_writer.Reset();
   g_writer.WriteStr(sym);
   g_writer.WriteI64(tick.time_msc);
   g_writer.WriteF64(tick.bid);
   g_writer.WriteF64(tick.ask);
   g_writer.WriteF64(tick.last);
   g_writer.WriteU64(tick.volume);
   g_writer.WriteU32((uint)tick.flags);
   g_writer.SendReply(req_id, MB_OP_GET_LAST_TICK);
}

void HandleCopyRates(const uint req_id)
{
   string sym      = g_reader.ReadStr(g_poll_buf);
   uint   tf_min   = g_reader.ReadU32(g_poll_buf);
   uint   start    = g_reader.ReadU32(g_poll_buf);
   uint   count    = g_reader.ReadU32(g_poll_buf);

   ENUM_TIMEFRAMES period = MapMinutesToMT5Period(tf_min);
   if(g_reader.Failed() || period == PERIOD_CURRENT)
   {
      MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_INVALID_PAYLOAD, 0, "invalid CopyRates request");
      return;
   }
   if(!SymbolSelect(sym, true))
   {
      MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_SYMBOL_NOT_FOUND, GetLastError(),
                    "symbol not found: " + sym);
      return;
   }

   datetime times[];
   double   opens[], highs[], lows[], closes[];
   long     vols[];
   int      spreads[];

   int c_t = CopyTime(sym, period, (int)start, (int)count, times);
   int c_o = CopyOpen(sym, period, (int)start, (int)count, opens);
   int c_h = CopyHigh(sym, period, (int)start, (int)count, highs);
   int c_l = CopyLow(sym, period, (int)start, (int)count, lows);
   int c_c = CopyClose(sym, period, (int)start, (int)count, closes);
   int c_v = CopyTickVolume(sym, period, (int)start, (int)count, vols);
   int c_s = CopySpread(sym, period, (int)start, (int)count, spreads);

   int n = MathMin(c_t, MathMin(c_o, MathMin(c_h, MathMin(c_l, MathMin(c_c, MathMin(c_v, c_s))))));
   if(n < 0)
   {
      MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_INTERNAL, GetLastError(),
                    "CopyRates failed on terminal");
      return;
   }

   // Pass contiguous MQL arrays straight into Rust SoA encoder (times in seconds -> DLL multiplies by 1000).
   bridge_reply_rates(req_id, times, opens, highs, lows, closes, vols, spreads, n, 0);
}

void HandleGetPositions(const uint req_id)
{
   string filter = g_reader.ReadStr(g_poll_buf);
   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_GET_POSITIONS, MB_EC_INVALID_PAYLOAD, 0, "invalid filter");
      return;
   }

   int total = PositionsTotal();
   ulong matched[];
   ArrayResize(matched, 0);

   for(int i = 0; i < total; i++)
   {
      ulong ticket = PositionGetTicket(i);
      if(ticket == 0) continue;
      if(StringLen(filter) > 0 && PositionGetString(POSITION_SYMBOL) != filter) continue;
      int sz = ArraySize(matched);
      ArrayResize(matched, sz + 1);
      matched[sz] = ticket;
   }

   g_writer.Reset();
   g_writer.WriteU32((uint)ArraySize(matched));
   for(int i = 0; i < ArraySize(matched); i++)
   {
      if(!PositionSelectByTicket(matched[i])) continue;
      ENUM_POSITION_TYPE ptype = (ENUM_POSITION_TYPE)PositionGetInteger(POSITION_TYPE);
      g_writer.WriteU64(matched[i]);
      g_writer.WriteStr(PositionGetString(POSITION_SYMBOL));
      g_writer.WriteU8((uchar)(ptype == POSITION_TYPE_BUY ? MB_SIDE_BUY : MB_SIDE_SELL));
      g_writer.WriteF64(PositionGetDouble(POSITION_VOLUME));
      g_writer.WriteF64(PositionGetDouble(POSITION_PRICE_OPEN));
      g_writer.WriteF64(PositionGetDouble(POSITION_PRICE_CURRENT));
      g_writer.WriteF64(PositionGetDouble(POSITION_SL));
      g_writer.WriteF64(PositionGetDouble(POSITION_TP));
      g_writer.WriteF64(PositionGetDouble(POSITION_PROFIT));
      g_writer.WriteF64(PositionGetDouble(POSITION_SWAP));
      g_writer.WriteF64(0.0); // Commission lives on deals in MT5
      g_writer.WriteI64(PositionGetInteger(POSITION_MAGIC));
      g_writer.WriteI64(PositionGetInteger(POSITION_TIME_MSC));
      g_writer.WriteStr(PositionGetString(POSITION_COMMENT));
   }
   g_writer.SendReply(req_id, MB_OP_GET_POSITIONS);
}

void HandleGetPendingOrders(const uint req_id)
{
   string filter = g_reader.ReadStr(g_poll_buf);
   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_GET_PENDING_ORDERS, MB_EC_INVALID_PAYLOAD, 0, "invalid filter");
      return;
   }

   int total = OrdersTotal();
   ulong matched[];
   ArrayResize(matched, 0);

   for(int i = 0; i < total; i++)
   {
      ulong ticket = OrderGetTicket(i);
      if(ticket == 0) continue;
      if(StringLen(filter) > 0 && OrderGetString(ORDER_SYMBOL) != filter) continue;
      int sz = ArraySize(matched);
      ArrayResize(matched, sz + 1);
      matched[sz] = ticket;
   }

   g_writer.Reset();
   g_writer.WriteU32((uint)ArraySize(matched));
   for(int i = 0; i < ArraySize(matched); i++)
   {
      if(!OrderSelect(matched[i])) continue;
      ENUM_ORDER_TYPE ot = (ENUM_ORDER_TYPE)OrderGetInteger(ORDER_TYPE);
      uchar side = MB_SIDE_BUY;
      uchar kind = MB_ORDERTYPE_LIMIT;
      if(ot == ORDER_TYPE_BUY_LIMIT)       { side = MB_SIDE_BUY;  kind = MB_ORDERTYPE_LIMIT; }
      else if(ot == ORDER_TYPE_SELL_LIMIT) { side = MB_SIDE_SELL; kind = MB_ORDERTYPE_LIMIT; }
      else if(ot == ORDER_TYPE_BUY_STOP)   { side = MB_SIDE_BUY;  kind = MB_ORDERTYPE_STOP; }
      else if(ot == ORDER_TYPE_SELL_STOP)  { side = MB_SIDE_SELL; kind = MB_ORDERTYPE_STOP; }
      else if(ot == ORDER_TYPE_BUY_STOP_LIMIT)  { side = MB_SIDE_BUY;  kind = MB_ORDERTYPE_STOPLIMIT; }
      else if(ot == ORDER_TYPE_SELL_STOP_LIMIT) { side = MB_SIDE_SELL; kind = MB_ORDERTYPE_STOPLIMIT; }

      g_writer.WriteU64(matched[i]);
      g_writer.WriteStr(OrderGetString(ORDER_SYMBOL));
      g_writer.WriteU8(side);
      g_writer.WriteU8(kind);
      g_writer.WriteF64(OrderGetDouble(ORDER_VOLUME_CURRENT));
      g_writer.WriteF64(OrderGetDouble(ORDER_PRICE_OPEN));
      g_writer.WriteF64(OrderGetDouble(ORDER_SL));
      g_writer.WriteF64(OrderGetDouble(ORDER_TP));
      g_writer.WriteI64(OrderGetInteger(ORDER_MAGIC));
      g_writer.WriteI64(OrderGetInteger(ORDER_TIME_SETUP_MSC));
      g_writer.WriteI64((long)OrderGetInteger(ORDER_TIME_EXPIRATION) * 1000);
      g_writer.WriteStr(OrderGetString(ORDER_COMMENT));
   }
   g_writer.SendReply(req_id, MB_OP_GET_PENDING_ORDERS);
}

void HandleSendOrder(const uint req_id)
{
   string sym     = g_reader.ReadStr(g_poll_buf);
   uchar  side    = g_reader.ReadU8(g_poll_buf);
   uchar  kind    = g_reader.ReadU8(g_poll_buf);
   double volume  = g_reader.ReadF64(g_poll_buf);
   double price   = g_reader.ReadF64(g_poll_buf);
   double sl      = g_reader.ReadF64(g_poll_buf);
   double tp      = g_reader.ReadF64(g_poll_buf);
   uint   dev     = g_reader.ReadU32(g_poll_buf);
   long   magic   = g_reader.ReadI64(g_poll_buf);
   long   exp_msc = g_reader.ReadI64(g_poll_buf);
   string comment = g_reader.ReadStr(g_poll_buf);

   if(g_reader.Failed() || !SymbolSelect(sym, true))
   {
      MB_ReplyError(req_id, MB_OP_SEND_ORDER, MB_EC_INVALID_PAYLOAD, GetLastError(),
                    "invalid SendOrder request or symbol");
      return;
   }

   MqlTick tick;
   if(!SymbolInfoTick(sym, tick))
   {
      MB_ReplyError(req_id, MB_OP_SEND_ORDER, MB_EC_SYMBOL_NOT_FOUND, GetLastError(),
                    "cannot read current tick for " + sym);
      return;
   }

   MqlTradeRequest req;
   MqlTradeResult  res;
   ZeroMemory(req);
   ZeroMemory(res);

   int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
   req.symbol    = sym;
   req.volume    = volume;
   req.sl        = (sl > 0.0) ? NormalizeDouble(sl, digits) : 0.0;
   req.tp        = (tp > 0.0) ? NormalizeDouble(tp, digits) : 0.0;
   req.deviation = dev;
   req.magic     = magic;
   req.comment   = comment;

   if(kind == MB_ORDERTYPE_MARKET)
   {
      req.action       = TRADE_ACTION_DEAL;
      req.type         = (side == MB_SIDE_BUY) ? ORDER_TYPE_BUY : ORDER_TYPE_SELL;
      req.price        = NormalizeDouble((price > 0.0) ? price : ((side == MB_SIDE_BUY) ? tick.ask : tick.bid), digits);
      req.type_filling = ResolveFillingMode(sym);
   }
   else
   {
      req.action       = TRADE_ACTION_PENDING;
      req.price        = NormalizeDouble(price, digits);
      req.type_filling = ORDER_FILLING_RETURN;
      if(kind == MB_ORDERTYPE_LIMIT)
         req.type = (side == MB_SIDE_BUY) ? ORDER_TYPE_BUY_LIMIT : ORDER_TYPE_SELL_LIMIT;
      else if(kind == MB_ORDERTYPE_STOP)
         req.type = (side == MB_SIDE_BUY) ? ORDER_TYPE_BUY_STOP : ORDER_TYPE_SELL_STOP;
      else
         req.type = (side == MB_SIDE_BUY) ? ORDER_TYPE_BUY_STOP_LIMIT : ORDER_TYPE_SELL_STOP_LIMIT;

      if(exp_msc > 0)
      {
         req.type_time  = ORDER_TIME_SPECIFIED;
         req.expiration = (datetime)(exp_msc / 1000);
      }
      else
      {
         req.type_time = ORDER_TIME_GTC;
      }
   }

   if(!OrderSend(req, res) || (res.retcode != TRADE_RETCODE_DONE && res.retcode != TRADE_RETCODE_PLACED))
   {
      MB_ReplyError(req_id, MB_OP_SEND_ORDER, MB_EC_BROKER_REJECTED, (int)res.retcode, res.comment);
      return;
   }

   WriteOrderResult(res.order, res.deal, (int)res.retcode, res.volume, res.price, res.comment);
   g_writer.SendReply(req_id, MB_OP_SEND_ORDER);
}

void HandleModifyOrder(const uint req_id)
{
   ulong  ticket  = g_reader.ReadU64(g_poll_buf);
   bool   is_pos  = g_reader.ReadBool(g_poll_buf);
   double price   = g_reader.ReadF64(g_poll_buf);
   double sl      = g_reader.ReadF64(g_poll_buf);
   double tp      = g_reader.ReadF64(g_poll_buf);
   long   exp_msc = g_reader.ReadI64(g_poll_buf);

   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_INVALID_PAYLOAD, 0, "invalid ModifyOrder payload");
      return;
   }

   MqlTradeRequest req;
   MqlTradeResult  res;
   ZeroMemory(req);
   ZeroMemory(res);

   if(is_pos)
   {
      if(!PositionSelectByTicket(ticket))
      {
         MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_BROKER_REJECTED, GetLastError(),
                       "position ticket not found");
         return;
      }
      string sym = PositionGetString(POSITION_SYMBOL);
      int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
      req.action   = TRADE_ACTION_SLTP;
      req.position = ticket;
      req.symbol   = sym;
      req.sl       = (sl > 0.0) ? NormalizeDouble(sl, digits) : 0.0;
      req.tp       = (tp > 0.0) ? NormalizeDouble(tp, digits) : 0.0;
   }
   else
   {
      if(!OrderSelect(ticket))
      {
         MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_BROKER_REJECTED, GetLastError(),
                       "pending order ticket not found");
         return;
      }
      string sym = OrderGetString(ORDER_SYMBOL);
      int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
      req.action = TRADE_ACTION_MODIFY;
      req.order  = ticket;
      req.symbol = sym;
      req.price  = NormalizeDouble((price > 0.0) ? price : OrderGetDouble(ORDER_PRICE_OPEN), digits);
      req.sl     = (sl > 0.0) ? NormalizeDouble(sl, digits) : 0.0;
      req.tp     = (tp > 0.0) ? NormalizeDouble(tp, digits) : 0.0;
      if(exp_msc > 0)
      {
         req.type_time  = ORDER_TIME_SPECIFIED;
         req.expiration = (datetime)(exp_msc / 1000);
      }
      else
      {
         req.type_time = (ENUM_ORDER_TYPE_TIME)OrderGetInteger(ORDER_TYPE_TIME);
      }
   }

   if(!OrderSend(req, res) || res.retcode != TRADE_RETCODE_DONE)
   {
      MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_BROKER_REJECTED, (int)res.retcode, res.comment);
      return;
   }

   WriteOrderResult(ticket, res.deal, (int)res.retcode, res.volume, res.price, res.comment);
   g_writer.SendReply(req_id, MB_OP_MODIFY_ORDER);
}

void HandleClosePosition(const uint req_id)
{
   ulong  ticket  = g_reader.ReadU64(g_poll_buf);
   double volume  = g_reader.ReadF64(g_poll_buf);
   uint   dev     = g_reader.ReadU32(g_poll_buf);
   string comment = g_reader.ReadStr(g_poll_buf);

   if(g_reader.Failed() || !PositionSelectByTicket(ticket))
   {
      MB_ReplyError(req_id, MB_OP_CLOSE_POSITION, MB_EC_BROKER_REJECTED, GetLastError(),
                    "position ticket not found");
      return;
   }

   string sym = PositionGetString(POSITION_SYMBOL);
   ENUM_POSITION_TYPE ptype = (ENUM_POSITION_TYPE)PositionGetInteger(POSITION_TYPE);
   double pos_vol = PositionGetDouble(POSITION_VOLUME);

   MqlTick tick;
   SymbolInfoTick(sym, tick);

   MqlTradeRequest req;
   MqlTradeResult  res;
   ZeroMemory(req);
   ZeroMemory(res);

   req.action       = TRADE_ACTION_DEAL;
   req.position     = ticket;
   req.symbol       = sym;
   req.volume       = (volume > 0.0 && volume < pos_vol) ? volume : pos_vol;
   req.type         = (ptype == POSITION_TYPE_BUY) ? ORDER_TYPE_SELL : ORDER_TYPE_BUY;
   req.price        = (ptype == POSITION_TYPE_BUY) ? tick.bid : tick.ask;
   req.deviation    = dev;
   req.comment      = comment;
   req.type_filling = ResolveFillingMode(sym);

   if(!OrderSend(req, res) || res.retcode != TRADE_RETCODE_DONE)
   {
      MB_ReplyError(req_id, MB_OP_CLOSE_POSITION, MB_EC_BROKER_REJECTED, (int)res.retcode, res.comment);
      return;
   }

   WriteOrderResult(res.order, res.deal, (int)res.retcode, res.volume, res.price, res.comment);
   g_writer.SendReply(req_id, MB_OP_CLOSE_POSITION);
}

void HandleCancelOrder(const uint req_id)
{
   ulong ticket = g_reader.ReadU64(g_poll_buf);
   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_CANCEL_ORDER, MB_EC_INVALID_PAYLOAD, 0, "invalid ticket");
      return;
   }

   MqlTradeRequest req;
   MqlTradeResult  res;
   ZeroMemory(req);
   ZeroMemory(res);

   req.action = TRADE_ACTION_REMOVE;
   req.order  = ticket;

   if(!OrderSend(req, res) || res.retcode != TRADE_RETCODE_DONE)
   {
      MB_ReplyError(req_id, MB_OP_CANCEL_ORDER, MB_EC_BROKER_REJECTED, (int)res.retcode, res.comment);
      return;
   }

   WriteOrderResult(ticket, 0, (int)res.retcode, 0.0, 0.0, res.comment);
   g_writer.SendReply(req_id, MB_OP_CANCEL_ORDER);
}

void DispatchCommand(const uint req_id, const ushort opcode, const int payload_len)
{
   g_reader.Reset(payload_len);
   switch(opcode)
   {
      case MB_OP_PING:               HandlePing(req_id); break;
      case MB_OP_GET_ACCOUNT_INFO:   HandleGetAccountInfo(req_id); break;
      case MB_OP_GET_TERMINAL_INFO:  HandleGetTerminalInfo(req_id); break;
      case MB_OP_GET_SYMBOL_INFO:    HandleGetSymbolInfo(req_id); break;
      case MB_OP_GET_LAST_TICK:      HandleGetLastTick(req_id); break;
      case MB_OP_COPY_RATES:         HandleCopyRates(req_id); break;
      case MB_OP_GET_POSITIONS:      HandleGetPositions(req_id); break;
      case MB_OP_GET_PENDING_ORDERS: HandleGetPendingOrders(req_id); break;
      case MB_OP_SEND_ORDER:         HandleSendOrder(req_id); break;
      case MB_OP_MODIFY_ORDER:       HandleModifyOrder(req_id); break;
      case MB_OP_CLOSE_POSITION:     HandleClosePosition(req_id); break;
      case MB_OP_CANCEL_ORDER:       HandleCancelOrder(req_id); break;
      default:
         MB_ReplyError(req_id, opcode, MB_EC_UNSUPPORTED_OPCODE, 0, "unsupported opcode");
         break;
   }
}

void DrainCommands(const int event_wait_us)
{
   uint   req_id = 0;
   ushort opcode = 0;
   int    payload_len = 0;
   ulong  start_us = (event_wait_us > 0) ? GetMicrosecondCount() : 0;

   for(int i = 0; i < InpMaxCmdBatch; i++)
   {
      int rc = bridge_poll_cmd(req_id, opcode, g_poll_buf, ArraySize(g_poll_buf), payload_len);
      if(rc == MB_STATUS_HAS_CMD)
      {
         DispatchCommand(req_id, opcode, payload_len);
         continue;
      }

      if(event_wait_us <= 0 || IsStopped() || bridge_client_count() <= 0)
         break;

      ulong elapsed = GetMicrosecondCount() - start_us;
      if(elapsed >= (ulong)event_wait_us)
         break;

      uint rem_us = (uint)((ulong)event_wait_us - elapsed);
      if(rem_us < 50)
         break;

      rc = bridge_poll_cmd_wait(req_id, opcode, g_poll_buf, ArraySize(g_poll_buf), payload_len, rem_us);
      if(rc == MB_STATUS_HAS_CMD)
      {
         DispatchCommand(req_id, opcode, payload_len);
         continue;
      }
      break;
   }
}

//+------------------------------------------------------------------+
//| MetaTrader Lifecycle                                             |
//+------------------------------------------------------------------+
int OnInit()
{
   if(!MQLInfoInteger(MQL_DLLS_ALLOWED))
   {
      Print("MetaBridgeEA ERROR: Enable 'Allow DLL imports' in the EA Dependencies tab.");
      return INIT_FAILED;
   }

   ArrayResize(g_poll_buf, 65536);
   ArrayResize(g_sub_buf, 16384);

   uchar host_bytes[], token_bytes[];
   int host_len  = MB_StringToUtf8(InpBindHost, host_bytes);
   int token_len = MB_StringToUtf8(InpAuthToken, token_bytes);

   uint caps = MB_CAP_SUPPORTS_BOOK_DEPTH | MB_CAP_SUPPORTS_REAL_VOLUME | MB_CAP_SUPPORTS_MILLIS_TICKS;
   int rc = bridge_start(host_bytes, host_len, InpBindPort,
                         token_bytes, token_len,
                         MB_PLATFORM_MT5, ResolveMarginMode(),
                         (uint)TerminalInfoInteger(TERMINAL_BUILD), caps);
   if(rc != MB_STATUS_OK)
   {
      PrintFormat("MetaBridgeEA ERROR: bridge_start(%s:%u) failed with code %d",
                  InpBindHost, InpBindPort, rc);
      return INIT_FAILED;
   }

   if(InpHighResTimer)
   {
      int trc = bridge_set_high_res_timer(1);
      if(trc != MB_STATUS_OK)
         PrintFormat("MetaBridgeEA WARN: bridge_set_high_res_timer(1) returned %d", trc);
   }

   EventSetMillisecondTimer(MathMax(1, InpTimerMs));
   PrintFormat("MetaBridgeEA listening on %s:%d (MT5 64-bit, build %d, hi_res_timer=%s, wait_us=%d)",
               InpBindHost, bridge_bound_port(), TerminalInfoInteger(TERMINAL_BUILD),
               InpHighResTimer ? "on" : "off", InpEventWaitUs);
   return INIT_SUCCEEDED;
}

void OnDeinit(const int reason)
{
   EventKillTimer();
   bridge_stop();
   if(InpShowComment) Comment("");
   PrintFormat("MetaBridgeEA stopped cleanly (reason=%d)", reason);
}

void OnTick()
{
   DrainCommands(0); // Never park inside OnTick()
   SyncSubscriptions();

   // Immediate push for the chart's own symbol on every tick.
   for(int i = 0; i < ArraySize(g_sub_symbols); i++)
   {
      if(g_sub_symbols[i] == _Symbol)
      {
         PushSymbolTickIfChanged(i);
         break;
      }
   }
}

void OnTimer()
{
   DrainCommands(MathMax(0, InpEventWaitUs));
   SyncSubscriptions();

   // Poll all subscribed symbols (covers multi-symbol streams beyond _Symbol).
   for(int i = 0; i < ArraySize(g_sub_symbols); i++)
   {
      PushSymbolTickIfChanged(i);
   }

   if(InpShowComment)
   {
      uint now = GetTickCount();
      if(now - g_last_ui_update >= 1000)
      {
         g_last_ui_update = now;
         Comment(StringFormat("MetaBridge MT5 | %s:%d | Clients: %d | Subscribed symbols: %d",
                              InpBindHost, bridge_bound_port(),
                              bridge_client_count(), ArraySize(g_sub_symbols)));
      }
   }
}
