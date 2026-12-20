//+------------------------------------------------------------------+
//| MetaBridgeEA.mq4                                                 |
//| Thin MetaTrader 4 (32-bit) Expert Advisor for MetaBridge MBP/1   |
//| License: MIT OR Apache-2.0                                       |
//+------------------------------------------------------------------+
#property copyright "MetaBridge Contributors"
#property version   "1.00"
#property strict

#include <MetaBridge/MetaBridgeFFI.mqh>
#include <MetaBridge/MetaBridgeCodec.mqh>

input string InpBindHost     = "127.0.0.1"; // TCP listen host (127.0.0.1 recommended)
input ushort InpBindPort     = 5556;        // TCP listen port
input string InpAuthToken    = "";          // Optional pre-shared auth token
input int    InpTimerMs       = 1;           // Command/tick poll timer in milliseconds
input int    InpMaxCmdBatch   = 64;          // Max commands drained per OnTimer/OnTick
input bool   InpHighResTimer  = true;        // Request 1 ms Windows timer (timeBeginPeriod(1))
input int    InpEventWaitUs   = 800;         // Event-driven condvar wait per OnTimer (µs, 0=off)
input bool   InpShowComment   = true;        // Show live bridge status on chart

uchar     g_poll_buf[];
uchar     g_sub_buf[];
CMBReader g_reader;
CMBWriter g_writer;

uint     g_sub_version = 0;
string   g_sub_symbols[];
datetime g_sub_last_sec[];
double   g_sub_last_bid[];
double   g_sub_last_ask[];
uint     g_last_ui_update = 0;

//+------------------------------------------------------------------+
//| Helpers                                                          |
//+------------------------------------------------------------------+
int MapMinutesToMT4Period(const uint minutes)
{
   switch(minutes)
   {
      case 1:     return PERIOD_M1;
      case 5:     return PERIOD_M5;
      case 15:    return PERIOD_M15;
      case 30:    return PERIOD_M30;
      case 60:    return PERIOD_H1;
      case 240:   return PERIOD_H4;
      case 1440:  return PERIOD_D1;
      case 10080: return PERIOD_W1;
      case 43200: return PERIOD_MN1;
      default:    return -1;
   }
}

void WriteOrderResult(const ulong ticket, const int retcode,
                      const double volume, const double price, const string comment)
{
   g_writer.Reset();
   g_writer.WriteU64(ticket);
   g_writer.WriteU64(0); // MT4 has no separate deal ticket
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

   if(tick.time == g_sub_last_sec[idx]
      && tick.bid == g_sub_last_bid[idx]
      && tick.ask == g_sub_last_ask[idx])
      return;

   g_sub_last_sec[idx] = tick.time;
   g_sub_last_bid[idx] = tick.bid;
   g_sub_last_ask[idx] = tick.ask;

   uchar sym_bytes[];
   int sym_len = MB_StringToUtf8(sym, sym_bytes);
   bridge_push_tick(sym_bytes, sym_len, (long)tick.time * 1000, tick.bid, tick.ask,
                    tick.last, tick.volume, 0);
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
      ArrayResize(g_sub_last_sec, 0);
      ArrayResize(g_sub_last_bid, 0);
      ArrayResize(g_sub_last_ask, 0);
      return;
   }

   string joined = CharArrayToString(g_sub_buf, 0, n, CP_UTF8);
   string parsed[];
   int count = StringSplit(joined, '\n', parsed);

   ArrayResize(g_sub_symbols, count);
   ArrayResize(g_sub_last_sec, count);
   ArrayResize(g_sub_last_bid, count);
   ArrayResize(g_sub_last_ask, count);

   for(int i = 0; i < count; i++)
   {
      g_sub_symbols[i] = parsed[i];
      g_sub_last_sec[i] = 0;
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
   int tm = (int)AccountInfoInteger(ACCOUNT_TRADE_MODE);
   uchar trade_mode = (tm == ACCOUNT_TRADE_MODE_REAL) ? 2 : ((tm == ACCOUNT_TRADE_MODE_CONTEST) ? 1 : 0);

   g_writer.Reset();
   g_writer.WriteI64(AccountInfoInteger(ACCOUNT_LOGIN));
   g_writer.WriteI32((int)AccountInfoInteger(ACCOUNT_LEVERAGE));
   g_writer.WriteU8(trade_mode);
   g_writer.WriteU8(MB_MARGIN_HEDGING); // MT4 is always hedging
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
   g_writer.WriteU8(MB_PLATFORM_MT4);
   g_writer.WriteU32((uint)TerminalInfoInteger(TERMINAL_BUILD));
   g_writer.WriteBool(IsConnected());
   g_writer.WriteBool(IsTradeAllowed());
   g_writer.WriteBool(IsDllsAllowed());
   g_writer.WriteI32(0);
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
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_BID));
   g_writer.WriteF64(SymbolInfoDouble(sym, SYMBOL_ASK));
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
   g_writer.WriteI64((long)tick.time * 1000);
   g_writer.WriteF64(tick.bid);
   g_writer.WriteF64(tick.ask);
   g_writer.WriteF64(tick.last);
   g_writer.WriteU64(tick.volume);
   g_writer.WriteU32(0);
   g_writer.SendReply(req_id, MB_OP_GET_LAST_TICK);
}

void HandleCopyRates(const uint req_id)
{
   string sym    = g_reader.ReadStr(g_poll_buf);
   uint   tf_min = g_reader.ReadU32(g_poll_buf);
   uint   start  = g_reader.ReadU32(g_poll_buf);
   uint   count  = g_reader.ReadU32(g_poll_buf);

   int period = MapMinutesToMT4Period(tf_min);
   if(g_reader.Failed())
   {
      MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_INVALID_PAYLOAD, 0, "invalid CopyRates payload");
      return;
   }
   if(period < 0)
   {
      MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_UNSUPPORTED_ON_PLATFORM, 0,
                    "timeframe not supported on MT4");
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

   // MT4 downloads history for unopened timeframes asynchronously on the first
   // Copy* call, returning 4066 (ERR_HISTORY_WILL_UPDATED) or 4073 (ERR_NO_HISTORY_DATA).
   const int err_history_updating = 4066;
   const int err_no_history       = 4073;
   const int max_sync_attempts    = 10;

   int n = -1;
   int last_err = 0;
   for(int attempt = 0; attempt < max_sync_attempts; attempt++)
   {
      ResetLastError();
      int c_t = CopyTime(sym, period, (int)start, (int)count, times);
      if(c_t >= 0)
      {
         int c_o = CopyOpen(sym, period, (int)start, (int)count, opens);
         int c_h = CopyHigh(sym, period, (int)start, (int)count, highs);
         int c_l = CopyLow(sym, period, (int)start, (int)count, lows);
         int c_c = CopyClose(sym, period, (int)start, (int)count, closes);
         int c_v = CopyTickVolume(sym, period, (int)start, (int)count, vols);
         n = MathMin(c_t, MathMin(c_o, MathMin(c_h, MathMin(c_l, MathMin(c_c, c_v)))));
         if(n >= 0)
            break;
      }

      last_err = GetLastError();
      if((last_err == err_history_updating || last_err == err_no_history)
         && attempt + 1 < max_sync_attempts
         && !IsStopped())
      {
         Sleep(50);
         RefreshRates();
         continue;
      }
      break;
   }

   if(n < 0)
   {
      if(last_err == err_history_updating || last_err == err_no_history)
      {
         MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_BUSY, last_err,
                       StringFormat("MT4 history still syncing for %s (tf=%u, err=%d); retry shortly",
                                    sym, tf_min, last_err));
      }
      else
      {
         MB_ReplyError(req_id, MB_OP_COPY_RATES, MB_EC_INTERNAL, last_err,
                       StringFormat("CopyRates failed on MT4 (err=%d)", last_err));
      }
      return;
   }

   // MT4 does not store historical per-bar spread; fill with current symbol spread.
   ArrayResize(spreads, n);
   int cur_spread = (int)SymbolInfoInteger(sym, SYMBOL_SPREAD);
   for(int i = 0; i < n; i++) spreads[i] = cur_spread;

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

   int total = OrdersTotal();
   int tickets[];
   ArrayResize(tickets, 0);

   for(int i = 0; i < total; i++)
   {
      if(!OrderSelect(i, SELECT_BY_POS, MODE_TRADES)) continue;
      int ot = OrderType();
      if(ot != OP_BUY && ot != OP_SELL) continue;
      if(StringLen(filter) > 0 && OrderSymbol() != filter) continue;
      int sz = ArraySize(tickets);
      ArrayResize(tickets, sz + 1);
      tickets[sz] = OrderTicket();
   }

   g_writer.Reset();
   g_writer.WriteU32((uint)ArraySize(tickets));
   for(int i = 0; i < ArraySize(tickets); i++)
   {
      if(!OrderSelect(tickets[i], SELECT_BY_TICKET, MODE_TRADES)) continue;
      g_writer.WriteU64((ulong)OrderTicket());
      g_writer.WriteStr(OrderSymbol());
      g_writer.WriteU8((uchar)(OrderType() == OP_BUY ? MB_SIDE_BUY : MB_SIDE_SELL));
      g_writer.WriteF64(OrderLots());
      g_writer.WriteF64(OrderOpenPrice());
      g_writer.WriteF64(OrderClosePrice());
      g_writer.WriteF64(OrderStopLoss());
      g_writer.WriteF64(OrderTakeProfit());
      g_writer.WriteF64(OrderProfit());
      g_writer.WriteF64(OrderSwap());
      g_writer.WriteF64(OrderCommission());
      g_writer.WriteI64((long)OrderMagicNumber());
      g_writer.WriteI64((long)OrderOpenTime() * 1000);
      g_writer.WriteStr(OrderComment());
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
   int tickets[];
   ArrayResize(tickets, 0);

   for(int i = 0; i < total; i++)
   {
      if(!OrderSelect(i, SELECT_BY_POS, MODE_TRADES)) continue;
      int ot = OrderType();
      if(ot == OP_BUY || ot == OP_SELL) continue;
      if(StringLen(filter) > 0 && OrderSymbol() != filter) continue;
      int sz = ArraySize(tickets);
      ArrayResize(tickets, sz + 1);
      tickets[sz] = OrderTicket();
   }

   g_writer.Reset();
   g_writer.WriteU32((uint)ArraySize(tickets));
   for(int i = 0; i < ArraySize(tickets); i++)
   {
      if(!OrderSelect(tickets[i], SELECT_BY_TICKET, MODE_TRADES)) continue;
      int ot = OrderType();
      uchar side = (ot == OP_BUYLIMIT || ot == OP_BUYSTOP) ? MB_SIDE_BUY : MB_SIDE_SELL;
      uchar kind = (ot == OP_BUYLIMIT || ot == OP_SELLLIMIT) ? MB_ORDERTYPE_LIMIT : MB_ORDERTYPE_STOP;

      g_writer.WriteU64((ulong)OrderTicket());
      g_writer.WriteStr(OrderSymbol());
      g_writer.WriteU8(side);
      g_writer.WriteU8(kind);
      g_writer.WriteF64(OrderLots());
      g_writer.WriteF64(OrderOpenPrice());
      g_writer.WriteF64(OrderStopLoss());
      g_writer.WriteF64(OrderTakeProfit());
      g_writer.WriteI64((long)OrderMagicNumber());
      g_writer.WriteI64((long)OrderOpenTime() * 1000);
      g_writer.WriteI64((long)OrderExpiration() * 1000);
      g_writer.WriteStr(OrderComment());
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
   if(kind == MB_ORDERTYPE_STOPLIMIT)
   {
      MB_ReplyError(req_id, MB_OP_SEND_ORDER, MB_EC_UNSUPPORTED_ON_PLATFORM, 0,
                    "StopLimit orders are not supported on MT4");
      return;
   }

   RefreshRates();
   int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
   int cmd = OP_BUY;
   double exec_price = price;
   if(kind == MB_ORDERTYPE_MARKET)
   {
      cmd = (side == MB_SIDE_BUY) ? OP_BUY : OP_SELL;
      if(exec_price <= 0.0)
         exec_price = (side == MB_SIDE_BUY) ? SymbolInfoDouble(sym, SYMBOL_ASK) : SymbolInfoDouble(sym, SYMBOL_BID);
   }
   else if(kind == MB_ORDERTYPE_LIMIT)
   {
      cmd = (side == MB_SIDE_BUY) ? OP_BUYLIMIT : OP_SELLLIMIT;
   }
   else
   {
      cmd = (side == MB_SIDE_BUY) ? OP_BUYSTOP : OP_SELLSTOP;
   }

   exec_price = NormalizeDouble(exec_price, digits);
   double norm_sl = (sl > 0.0) ? NormalizeDouble(sl, digits) : 0.0;
   double norm_tp = (tp > 0.0) ? NormalizeDouble(tp, digits) : 0.0;

   datetime exp = (exp_msc > 0) ? (datetime)(exp_msc / 1000) : 0;
   int ticket = OrderSend(sym, cmd, volume, exec_price, (int)dev, norm_sl, norm_tp, comment, (int)magic, exp, clrNONE);
   if(ticket < 0)
   {
      int err = GetLastError();
      MB_ReplyError(req_id, MB_OP_SEND_ORDER, MB_EC_BROKER_REJECTED, err,
                    StringFormat("OrderSend failed (err=%d)", err));
      return;
   }

   double filled_price = exec_price;
   if(OrderSelect(ticket, SELECT_BY_TICKET)) filled_price = OrderOpenPrice();
   WriteOrderResult((ulong)ticket, 0, volume, filled_price, "OK");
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

   if(g_reader.Failed() || !OrderSelect((int)ticket, SELECT_BY_TICKET, MODE_TRADES))
   {
      MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_BROKER_REJECTED, GetLastError(),
                    "order ticket not found");
      return;
   }

   string sym = OrderSymbol();
   int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
   double target_price = NormalizeDouble((is_pos || price <= 0.0) ? OrderOpenPrice() : price, digits);
   double norm_sl = (sl > 0.0) ? NormalizeDouble(sl, digits) : 0.0;
   double norm_tp = (tp > 0.0) ? NormalizeDouble(tp, digits) : 0.0;
   datetime exp = (exp_msc > 0) ? (datetime)(exp_msc / 1000) : OrderExpiration();
   if(!OrderModify((int)ticket, target_price, norm_sl, norm_tp, exp, clrNONE))
   {
      int err = GetLastError();
      MB_ReplyError(req_id, MB_OP_MODIFY_ORDER, MB_EC_BROKER_REJECTED, err,
                    StringFormat("OrderModify failed (err=%d)", err));
      return;
   }

   WriteOrderResult(ticket, 0, 0.0, target_price, "OK");
   g_writer.SendReply(req_id, MB_OP_MODIFY_ORDER);
}

void HandleClosePosition(const uint req_id)
{
   ulong  ticket  = g_reader.ReadU64(g_poll_buf);
   double volume  = g_reader.ReadF64(g_poll_buf);
   uint   dev     = g_reader.ReadU32(g_poll_buf);
   string comment = g_reader.ReadStr(g_poll_buf);

   if(g_reader.Failed() || !OrderSelect((int)ticket, SELECT_BY_TICKET, MODE_TRADES))
   {
      MB_ReplyError(req_id, MB_OP_CLOSE_POSITION, MB_EC_BROKER_REJECTED, GetLastError(),
                    "position ticket not found");
      return;
   }

   RefreshRates();
   string sym = OrderSymbol();
   int digits = (int)SymbolInfoInteger(sym, SYMBOL_DIGITS);
   double close_vol = (volume > 0.0 && volume < OrderLots()) ? volume : OrderLots();
   double close_price = NormalizeDouble((OrderType() == OP_BUY) ? SymbolInfoDouble(sym, SYMBOL_BID) : SymbolInfoDouble(sym, SYMBOL_ASK), digits);

   if(!OrderClose((int)ticket, close_vol, close_price, (int)dev, clrNONE))
   {
      int err = GetLastError();
      MB_ReplyError(req_id, MB_OP_CLOSE_POSITION, MB_EC_BROKER_REJECTED, err,
                    StringFormat("OrderClose failed (err=%d)", err));
      return;
   }

   WriteOrderResult(ticket, 0, close_vol, close_price, "OK");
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
   if(!OrderDelete((int)ticket, clrNONE))
   {
      int err = GetLastError();
      MB_ReplyError(req_id, MB_OP_CANCEL_ORDER, MB_EC_BROKER_REJECTED, err,
                    StringFormat("OrderDelete failed (err=%d)", err));
      return;
   }
   WriteOrderResult(ticket, 0, 0.0, 0.0, "OK");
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
   if(!IsDllsAllowed())
   {
      Print("MetaBridgeEA ERROR: Enable 'Allow DLL imports' in terminal/EA settings.");
      return INIT_FAILED;
   }

   ArrayResize(g_poll_buf, 65536);
   ArrayResize(g_sub_buf, 16384);

   uchar host_bytes[], token_bytes[];
   int host_len  = MB_StringToUtf8(InpBindHost, host_bytes);
   int token_len = MB_StringToUtf8(InpAuthToken, token_bytes);

   int rc = bridge_start(host_bytes, host_len, InpBindPort,
                         token_bytes, token_len,
                         MB_PLATFORM_MT4, MB_MARGIN_HEDGING,
                         (uint)TerminalInfoInteger(TERMINAL_BUILD), 0);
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
   PrintFormat("MetaBridgeEA listening on %s:%d (MT4 32-bit, build %d, hi_res_timer=%s, wait_us=%d)",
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
   DrainCommands(0);
   SyncSubscriptions();

   for(int i = 0; i < ArraySize(g_sub_symbols); i++)
   {
      if(g_sub_symbols[i] == Symbol())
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
         Comment(StringFormat("MetaBridge MT4 | %s:%d | Clients: %d | Subscribed symbols: %d",
                              InpBindHost, bridge_bound_port(),
                              bridge_client_count(), ArraySize(g_sub_symbols)));
      }
   }
}
