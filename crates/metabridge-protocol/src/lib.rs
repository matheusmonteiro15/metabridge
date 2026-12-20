//! Zero-dependency Little-Endian binary wire protocol (`MBP/1`) for MetaBridge (MT4 & MT5).

pub mod codec;
pub mod error;
pub mod frame;
pub mod opcodes;
pub mod types;

pub use codec::{BufReader, BufWriter, Decode, Encode};
pub use error::{ErrorCode, ErrorPayload, ProtocolError};
pub use frame::{
    FLAG_IS_MT5, Frame, FrameDecoder, FrameHeader, HEADER_LEN, MAGIC, MAX_PAYLOAD_LEN, MsgType,
    PROTOCOL_VERSION,
};
pub use opcodes::Opcode;
pub use types::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_header_magic_and_roundtrip() {
        let hdr = FrameHeader {
            version: PROTOCOL_VERSION,
            msg_type: MsgType::Request,
            opcode: Opcode::SendOrder,
            flags: FLAG_IS_MT5,
            request_id: 0x1234_5678,
            payload_len: 42,
        };
        let bytes = hdr.encode_bytes();
        assert_eq!(&bytes[0..2], b"MT");
        assert_eq!(bytes[2], 1);
        assert_eq!(bytes[3], MsgType::Request as u8);
        let decoded = FrameHeader::decode_bytes(&bytes).unwrap();
        assert_eq!(decoded, hdr);
    }

    #[test]
    fn decoder_handles_byte_by_byte_fragmentation_and_coalescing() {
        let f1 = Frame::new(
            MsgType::Request,
            Opcode::Ping,
            0,
            7,
            PingRequest {
                client_ts_ns: 999_111_222,
                mode: PingMode::DllFastPath,
            }
            .to_bytes()
            .unwrap(),
        )
        .unwrap();
        let f2 = Frame::new(
            MsgType::Event,
            Opcode::TickEvent,
            FLAG_IS_MT5,
            0,
            Tick {
                symbol: "EURUSD".into(),
                time_msc: 1_735_000_000_123,
                bid: 1.08451,
                ask: 1.08455,
                last: 1.08453,
                volume: 12,
                flags: 6,
            }
            .to_bytes()
            .unwrap(),
        )
        .unwrap();

        let mut wire = Vec::new();
        f1.encode_into(&mut wire);
        f2.encode_into(&mut wire);

        // Feed 1 byte at a time (worst-case TCP fragmentation)
        let mut decoder = FrameDecoder::new();
        let mut out = Vec::new();
        for b in wire {
            decoder.push_bytes(&[b]);
            while let Some(frame) = decoder.next_frame().unwrap() {
                out.push(frame);
            }
        }
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], f1);
        assert_eq!(out[1], f2);
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn decoder_rejects_bad_magic_and_oversized_payload() {
        let mut dec = FrameDecoder::with_max_payload(64);
        dec.push_bytes(&[0x00, 0x00, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(matches!(
            dec.next_frame(),
            Err(ProtocolError::InvalidMagic([0, 0]))
        ));

        let mut dec2 = FrameDecoder::with_max_payload(64);
        let hdr = FrameHeader {
            version: PROTOCOL_VERSION,
            msg_type: MsgType::Request,
            opcode: Opcode::CopyRates,
            flags: 0,
            request_id: 1,
            payload_len: 128,
        };
        dec2.push_bytes(&hdr.encode_bytes());
        assert!(matches!(
            dec2.next_frame(),
            Err(ProtocolError::PayloadTooLarge { len: 128, max: 64 })
        ));
    }

    #[test]
    fn rates_batch_soa_roundtrip_and_slice_encoder() {
        let batch = RatesBatch {
            flags: 0,
            times_msc: vec![1_700_000_000_000, 1_700_000_060_000, 1_700_000_120_000],
            opens: vec![1.1000, 1.1010, 1.1020],
            highs: vec![1.1025, 1.1030, 1.1040],
            lows: vec![1.0990, 1.1005, 1.1015],
            closes: vec![1.1010, 1.1020, 1.1035],
            tick_volumes: vec![150, 220, 180],
            spreads: vec![5, 4, 6],
        };

        let bytes_struct = batch.to_bytes().unwrap();
        let bytes_slices = encode_rates_slices(
            batch.flags,
            &batch.times_msc,
            &batch.opens,
            &batch.highs,
            &batch.lows,
            &batch.closes,
            &batch.tick_volumes,
            &batch.spreads,
        )
        .unwrap();
        assert_eq!(bytes_struct, bytes_slices);

        let decoded = RatesBatch::from_bytes(&bytes_struct).unwrap();
        assert_eq!(decoded, batch);
        assert_eq!(decoded.bars().len(), 3);
        assert_eq!(decoded.get(2).unwrap().close, 1.1035);
    }

    #[test]
    fn all_domain_payloads_roundtrip() {
        fn check<T: Encode + Decode + PartialEq + core::fmt::Debug>(val: &T) {
            let bytes = val.to_bytes().unwrap();
            let decoded = T::from_bytes(&bytes).unwrap();
            assert_eq!(&decoded, val);
        }

        check(&HandshakeRequest {
            protocol_version: PROTOCOL_VERSION,
            client_name: "metabridge-rs".into(),
            auth_token: "s3cr3t".into(),
        });
        check(&TerminalCapabilities {
            protocol_version: PROTOCOL_VERSION,
            platform: Platform::Mt5,
            margin_mode: MarginMode::Hedging,
            timestamp_precision: TimestampPrecision::Millisecond,
            capabilities_flags: CAP_SUPPORTS_BOOK_DEPTH | CAP_SUPPORTS_MILLIS_TICKS,
            terminal_build: 4620,
        });
        check(&AccountInfo {
            login: 12345678,
            leverage: 100,
            trade_mode: TradeMode::Demo,
            margin_mode: MarginMode::Hedging,
            trade_allowed: true,
            balance: 10_000.50,
            equity: 10_125.75,
            margin: 350.0,
            margin_free: 9_775.75,
            profit: 125.25,
            currency: "USD".into(),
            server: "Broker-Demo".into(),
            company: "Broker Ltd".into(),
        });
        check(&TerminalInfo {
            platform: Platform::Mt5,
            build: 4620,
            connected: true,
            trade_allowed: true,
            dlls_allowed: true,
            ping_last_us: 12_500,
            name: "MetaTrader 5".into(),
            company: "MetaQuotes".into(),
        });
        check(&SymbolInfo {
            symbol: "EURUSD".into(),
            digits: 5,
            spread: 4,
            stops_level: 10,
            point: 0.00001,
            tick_size: 0.00001,
            tick_value: 1.0,
            contract_size: 100_000.0,
            volume_min: 0.01,
            volume_max: 500.0,
            volume_step: 0.01,
            bid: 1.0845,
            ask: 1.08454,
            currency_base: "EUR".into(),
            currency_profit: "USD".into(),
        });
        check(&CopyRatesRequest {
            symbol: "EURUSD".into(),
            timeframe: Timeframe::M15,
            start_pos: 0,
            count: 500,
        });
        check(&SubscribeTicksRequest {
            action: SubscribeAction::Subscribe,
            symbols: vec!["EURUSD".into(), "XAUUSD".into()],
        });
        check(&SubscribeTicksResponse {
            symbols: vec!["EURUSD".into(), "XAUUSD".into()],
        });
        check(&PositionsResponse {
            positions: vec![Position {
                ticket: 987654321,
                symbol: "EURUSD".into(),
                side: OrderSide::Buy,
                volume: 0.10,
                price_open: 1.0800,
                price_current: 1.0850,
                sl: 1.0750,
                tp: 1.0950,
                profit: 50.0,
                swap: -0.45,
                commission: -0.70,
                magic: 202601,
                time_open_msc: 1_735_000_000_000,
                comment: "algo-v1".into(),
            }],
        });
        check(&PendingOrdersResponse {
            orders: vec![PendingOrder {
                ticket: 987654322,
                symbol: "GBPUSD".into(),
                side: OrderSide::Sell,
                order_type: OrderType::Limit,
                volume: 0.25,
                price_open: 1.2900,
                sl: 1.2950,
                tp: 1.2800,
                magic: 202601,
                time_setup_msc: 1_735_000_010_000,
                expiration_msc: 0,
                comment: "pending-test".into(),
            }],
        });
        check(&OrderRequest {
            symbol: "EURUSD".into(),
            side: OrderSide::Buy,
            order_type: OrderType::Market,
            volume: 0.05,
            price: 0.0,
            sl: 1.0700,
            tp: 1.0900,
            deviation_points: 20,
            magic: 42,
            expiration_msc: 0,
            comment: "entry".into(),
        });
        check(&ModifyOrderRequest {
            ticket: 123,
            is_position: true,
            price: 0.0,
            sl: 1.0750,
            tp: 1.0950,
            expiration_msc: 0,
        });
        check(&ClosePositionRequest {
            ticket: 123,
            volume: 0.0,
            deviation_points: 15,
            comment: "exit".into(),
        });
        check(&CancelOrderRequest { ticket: 456 });
        check(&OrderResult {
            ticket: 999,
            deal_ticket: 1000,
            retcode: 10009,
            executed_volume: 0.05,
            executed_price: 1.08455,
            comment: "Request executed".into(),
        });
        check(&ErrorPayload::new(
            ErrorCode::BrokerRejected,
            10019,
            "No enough money",
        ));
    }
}
