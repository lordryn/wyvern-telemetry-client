use bytes::Bytes;
use futures_core::Stream;
use http::uri::PathAndQuery;
use prost::Message;
use serde_json::json;
use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::body::BoxBody;
use tonic::server::{Grpc, NamedService, ServerStreamingService};
use tonic::transport::Server;
use tonic::{Request, Response, Status};
use wyvern_telemetry::preview::frame::{
    Actor, ActorState, Diagnostics, Flight, FlightState, Game, Gauge, Instruments, Vehicle,
    VehicleState, Vitals, WireFrame,
};
use wyvern_telemetry::preview::grpc::{
    desktop_preview_sample, read_single_frame, CockpitStreamSession, RawBytesCodec,
    StreamError, TELEMETRY_STREAM_PATH,
};

#[derive(Clone)]
struct MockScTelemetryService {
    expected_passphrase: String,
    frame_bytes: Bytes,
}

impl NamedService for MockScTelemetryService {
    const NAME: &'static str = "sc.game.telemetry.v1.GameTelemetryService";
}

impl tower_service::Service<http::Request<BoxBody>> for MockScTelemetryService {
    type Response = http::Response<BoxBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn std::future::Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: http::Request<BoxBody>) -> Self::Future {
        let svc = StreamHandler(self.clone());
        Box::pin(async move {
            if req.uri().path() != TELEMETRY_STREAM_PATH {
                return Ok(Status::unimplemented("unknown method").into_http());
            }
            let mut grpc = Grpc::new(RawBytesCodec);
            Ok(grpc.server_streaming(svc, req).await)
        })
    }
}

#[derive(Clone)]
struct StreamHandler(MockScTelemetryService);

impl ServerStreamingService<Bytes> for StreamHandler {
    type Response = Vec<u8>;
    type ResponseStream =
        Pin<Box<dyn Stream<Item = Result<Vec<u8>, Status>> + Send + 'static>>;
    type Future =
        Pin<Box<dyn std::future::Future<Output = Result<Response<Self::ResponseStream>, Status>> + Send>>;

    fn call(&mut self, request: Request<Bytes>) -> Self::Future {
        let expected_hdr = format!("Bearer {}", self.0.expected_passphrase);
        let actual_hdr = request
            .metadata()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let payload = self.0.frame_bytes.to_vec();

        Box::pin(async move {
            if actual_hdr != expected_hdr {
                return Err(Status::unauthenticated("invalid passphrase"));
            }
            let (tx, rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, Status>>(8);
            tokio::spawn(async move {
                while tx.send(Ok(payload.clone())).await.is_ok() {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            });
            let stream: Self::ResponseStream =
                Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx));
            Ok(Response::new(stream))
        })
    }
}

fn build_synthetic_sc_frame() -> Bytes {
    let wf = WireFrame {
        actor: Some(Actor {
            vitals: Some(Vitals {
                health: Some(Gauge {
                    current: Some(88.0),
                    maximum: Some(100.0),
                }),
            }),
            state: Some(ActorState {
                locomotion: Some(3), // seated
                role: Some(1),       // pilot
                seat: Some("Seat_Pilot".to_string()),
                operator: Some(2), // flight
                location: None,
            }),
        }),
        vehicle: Some(Vehicle {
            state: Some(VehicleState {
                display_name: Some("ANVL Arrow".to_string()),
                class_name: Some("ANVL_Arrow".to_string()),
                maker: Some("Anvil".to_string()),
                warnings: None,
                flight: Some(Flight {
                    state: Some(FlightState {
                        landed: Some(false),
                        gear: Some(1), // retracted
                        vtol: None,
                    }),
                    settings: None,
                    instruments: Some(Instruments {
                        speed: Some(215.0),
                        hydrogen_fuel: Some(0.84),
                        quantum_fuel: Some(0.5),
                        g_meter: None,
                        boost: None,
                        altitude: Some(1250.0),
                        radar_altitude: None,
                        vertical_speed: Some(12.0),
                        heading: Some(180.0),
                    }),
                }),
                power: None,
                shields: None,
                health: Some(0.95),
                master: None,
                quantum: None,
            }),
        }),
        events: None,
        game: Some(Game {
            state: Some(3), // in_game
            mode: Some("SC_Default".to_string()),
            debug: Some(Diagnostics {
                server: None,
                shard_id: Some("shard-01".to_string()),
                shard_name: Some("pub_use1b_999".to_string()),
            }),
        }),
    };
    let mut buf = Vec::new();
    wf.encode(&mut buf).unwrap();
    let _ = PathAndQuery::from_static(TELEMETRY_STREAM_PATH);
    Bytes::from(buf)
}

#[tokio::test]
async fn streams_and_validates_live_grpc_frames_and_rejects_bad_passphrase() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let endpoint = format!("http://127.0.0.1:{port}");

    let svc = MockScTelemetryService {
        expected_passphrase: "valid-sc5-passphrase".to_string(),
        frame_bytes: build_synthetic_sc_frame(),
    };

    let srv = tokio::spawn(async move {
        Server::builder()
            .add_service(svc)
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
            .unwrap();
    });

    // 1. Rejected passphrase maps to game_passphrase_required_or_rejected
    let bad = read_single_frame(&endpoint, "wrong-passphrase").await;
    assert_eq!(bad["source_state"], json!("unavailable"));
    assert_eq!(
        bad["reason"],
        json!("game_passphrase_required_or_rejected")
    );

    // 2. Valid passphrase decodes frame & desktop preview
    let (preview_reading, reason) =
        desktop_preview_sample(&endpoint, "valid-sc5-passphrase", true, None)
            .await
            .unwrap();
    assert!(reason.is_none());
    assert_eq!(preview_reading["source_state"], json!("available"));
    assert_eq!(preview_reading["ship_model"], json!("ANVL Arrow"));
    assert_eq!(preview_reading["player_health_pct"], json!(88.0));
    assert_eq!(preview_reading["ship_state"], json!("in_flight"));
    assert_eq!(preview_reading["shard_id"], json!("shard-01"));

    // 3. CockpitStreamSession yields snapshot and detects auth rejection
    let session_bad =
        CockpitStreamSession::start(endpoint.clone(), "wrong-passphrase".to_string());
    let err = session_bad
        .next_snapshot(1, true, &std::collections::HashMap::new())
        .await;
    assert_eq!(err, Err(StreamError::GamePassphraseRejected));
    session_bad.stop();

    let session_ok =
        CockpitStreamSession::start(endpoint.clone(), "valid-sc5-passphrase".to_string());
    let snap = session_ok
        .next_snapshot(1, true, &std::collections::HashMap::new())
        .await
        .unwrap();
    assert_eq!(snap["sequence"], json!(1));
    assert_eq!(snap["ship_model"], json!("ANVL Arrow"));
    session_ok.stop();

    srv.abort();
}
