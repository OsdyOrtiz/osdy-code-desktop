use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener};

use ed25519_dalek::{Signature, VerifyingKey};
use gentle_core::remote::devices::RelayKeys;
use gentle_core::remote::protocol::Desktop;
use serde_json::{Value, json};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::protocol::frame::coding::CloseCode;

use super::super::server::{
    Ask, INVENTORY_QUEUE, InventoryOp, InventoryReply, relay_token_hash, token_hash,
};
use super::super::{FixtureFolder, devices};
use super::*;

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwd-_8";
const NONCE: &str = "00112233445566778899aabbccddeeff";

impl Keys {
    fn generate() -> Self {
        Self::from_items(&Self::new_admission().unwrap(), &Self::new_noise().unwrap()).unwrap()
    }
}

/// The directly paired `d1`, whose token is `secret`.
fn direct_device() -> Value {
    json!({"id": "d1", "name": "Pixel 8", "platform": "android",
           "tokenSha256": token_hash("secret"), "pairedAtMs": 1})
}

fn folder(name: &str) -> FixtureFolder {
    let dir = FixtureFolder::new(name);
    let store = json!({"devices": [direct_device()]});
    std::fs::write(dir.join("remote-devices.json"), store.to_string()).unwrap();
    dir
}

/// `d1` and the phone `r1`, paired over the relay with the Noise key `noise`
/// and the admission key `admission`, whose token is `relay-token`.
fn relay_folder(name: &str, noise: &[u8], admission: &str) -> FixtureFolder {
    let dir = FixtureFolder::new(name);
    let store = json!({"devices": [direct_device(),
        {"id": "r1", "name": "Old phone", "platform": "android",
         "tokenSha256": relay_token_hash("relay-token"), "pairedAtMs": 2,
         "relay": {"noise": hex(noise), "admission": admission}}
    ]});
    std::fs::write(dir.join("remote-devices.json"), store.to_string()).unwrap();
    dir
}

/// What the screen shares with connections, with a UI that answers dialog
/// replay and both lists, and counts every other request it receives.
fn shared() -> (Arc<Shared>, async_channel::Receiver<Ask>, Arc<AtomicU64>) {
    let (inventory, ui) = async_channel::bounded(INVENTORY_QUEUE);
    let (asks, asked) = async_channel::unbounded();
    let shared = Arc::new(Shared {
        inventory,
        dialog_listeners: Default::default(),
        latest_inventory: Mutex::new(None),
        latest_pal: Mutex::new(None),
        pal_sprite: Mutex::new(None),
        transcripts: Default::default(),
        pairing: Mutex::new(None),
        asks,
        changed: async_channel::unbounded().0,
        revoked: Mutex::new(HashSet::new()),
        preview_registries: Default::default(),
        connections: Default::default(),
        relay: Default::default(),
    });
    let others = Arc::new(AtomicU64::new(0));
    let (weak, counted) = (Arc::downgrade(&shared), others.clone());
    std::thread::spawn(move || {
        while let Ok(ask) = ui.recv_blocking() {
            let Some(shared) = weak.upgrade() else { break };
            let reply = match &ask.op {
                InventoryOp::ListenDialogs => {
                    InventoryReply::Listening(shared.listen_dialogs(vec![]))
                }
                InventoryOp::Previews { .. } => {
                    InventoryReply::Previews(vec!["http://localhost:5173/".into()])
                }
                InventoryOp::List => InventoryReply::Agents(Default::default()),
                _ => {
                    counted.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            };
            let _ = ask.answer.send(reply);
        }
    });
    (shared, asked, others)
}

fn identity(dir: &FixtureFolder, shared: &Arc<Shared>) -> Identity {
    Identity {
        devices: Some(dir.join("remote-devices.json")),
        desktop: Desktop {
            name: "Osdy's Mac".into(),
            version: "9.9.9".into(),
        },
        shared: shared.clone(),
    }
}

/// A relay on loopback, and the link to it.
fn fake_relay() -> (TcpListener, Access) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let access = Access::parse(&format!("http://{address}/#{KEY}")).unwrap();
    (listener, access)
}

fn unhex(text: &str) -> [u8; 32] {
    std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
}

fn text<S: std::io::Read + std::io::Write>(ws: &mut WebSocket<S>) -> String {
    match ws.read().unwrap() {
        Message::Text(text) => text.as_str().to_owned(),
        other => panic!("expected a text control, got {other:?}"),
    }
}

fn binary<S: std::io::Read + std::io::Write>(ws: &mut WebSocket<S>) -> Vec<u8> {
    loop {
        match ws.read().unwrap() {
            Message::Binary(bytes) => return bytes.to_vec(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("expected a binary message, got {other:?}"),
        }
    }
}

/// The upgrade of the next desktop (W1): its path and `Authorization`.
#[allow(clippy::result_large_err)]
fn upgrade(listener: &TcpListener) -> (WebSocket<TcpStream>, String, Option<String>) {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (mut path, mut authorization) = (String::new(), None);
    let ws = tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
        path = request.uri().to_string();
        authorization = request
            .headers()
            .get("Authorization")
            .map(|value| value.to_str().unwrap().to_owned());
        Ok(response)
    })
    .unwrap();
    (ws, path, authorization)
}

/// The relay's side of a registration (W1–W3): the key, the request verified
/// against the route in the URL, then `registered`. The phone it names.
fn admit(listener: &TcpListener) -> (WebSocket<TcpStream>, String) {
    let (mut ws, path, authorization) = upgrade(listener);
    assert_eq!(authorization, Some(format!("Bearer {KEY}")));
    let request = text(&mut ws);
    let words: Vec<&str> = request.split(' ').collect();
    let &["register", route, phone] = words.as_slice() else {
        panic!("not a registration: {request}");
    };
    assert_eq!(path, format!("/v1/desktop/{route}"));
    let challenge: [u8; 32] = std::array::from_fn(|i| i as u8 ^ 0x5a);
    ws.send(Message::binary(challenge.to_vec())).unwrap();
    let signature = Signature::from_slice(&binary(&mut ws)).unwrap();
    let mut proof = format!("osdy-relay-v1:{request}:").into_bytes();
    proof.extend(challenge);
    VerifyingKey::from_bytes(&unhex(route))
        .unwrap()
        .verify_strict(&proof, &signature)
        .expect("the registration is signed by the route's key");
    ws.send(Message::text("registered")).unwrap();
    let phone = phone.to_owned();
    (ws, phone)
}

/// `incoming`, `accept` and `ready`: a circuit up to the phone's handshake.
fn open_circuit(ws: &mut WebSocket<TcpStream>) {
    ws.send(Message::text("incoming")).unwrap();
    assert_eq!(text(ws), "accept");
    ws.send(Message::text(format!("ready {NONCE}"))).unwrap();
}

fn initiator(phone: &[u8], desktop: &[u8; 32], prologue: &str) -> snow::HandshakeState {
    snow::Builder::new(NOISE.parse().unwrap())
        .local_private_key(phone)
        .unwrap()
        .remote_public_key(desktop)
        .unwrap()
        .prologue(prologue.as_bytes())
        .unwrap()
        .build_initiator()
        .unwrap()
}

/// A synthetic phone on the far side of a circuit.
struct Phone<S = TcpStream> {
    ws: WebSocket<S>,
    noise: snow::TransportState,
    inbound: Reassembly,
}

impl Phone {
    fn open(mut ws: WebSocket<TcpStream>, keys: &Keys, phone: &snow::Keypair) -> Self {
        open_circuit(&mut ws);
        Self::handshake(ws, keys, NONCE, phone)
    }
}

impl<S: std::io::Read + std::io::Write> Phone<S> {
    /// Noise IK (W7) after `ready <nonce>`.
    fn handshake(mut ws: WebSocket<S>, keys: &Keys, nonce: &str, phone: &snow::Keypair) -> Self {
        let prologue = format!("relay-v1/{}/ready {nonce}", keys.route());
        let mut state = initiator(&phone.private, &keys.noise_public, &prologue);
        let mut buffer = vec![0; MAX_MESSAGE];
        let length = state.write_message(&[], &mut buffer).unwrap();
        ws.send(Message::binary(buffer[..length].to_vec())).unwrap();
        let reply = binary(&mut ws);
        assert_eq!(state.read_message(&reply, &mut buffer).unwrap(), 0);
        Self {
            ws,
            noise: state.into_transport_mode().unwrap(),
            inbound: Reassembly::default(),
        }
    }

    fn send_record(&mut self, record: &[u8]) -> tungstenite::Result<()> {
        let mut message = vec![0; MAX_MESSAGE];
        let length = self.noise.write_message(record, &mut message).unwrap();
        self.ws.send(Message::binary(message[..length].to_vec()))
    }

    fn send(&mut self, frame: Value) {
        for record in relay::text_records(&frame.to_string()) {
            self.send_record(&record).unwrap();
        }
    }

    fn record(&mut self) -> Record {
        loop {
            let bytes = binary(&mut self.ws);
            let mut record = vec![0; bytes.len()];
            let length = self.noise.read_message(&bytes, &mut record).unwrap();
            if let Some(record) = self.inbound.push(&record[..length]).unwrap() {
                return record;
            }
        }
    }

    fn reply(&mut self) -> Value {
        loop {
            match self.record() {
                Record::Text(text) => return serde_json::from_str(&text).unwrap(),
                Record::Ping | Record::Pong => {}
                other => panic!("expected a frame, got {other:?}"),
            }
        }
    }

    fn closed_with(&mut self) -> u16 {
        loop {
            if let Record::Close(code, _) = self.record() {
                return code;
            }
        }
    }
}

fn keypair() -> snow::Keypair {
    snow::Builder::new(NOISE.parse().unwrap())
        .generate_keypair()
        .unwrap()
}

fn hello(token: &str) -> Value {
    json!({"id": "h", "method": "hello", "params": {"protocol": 1, "token": token}})
}

fn pair(code: &str) -> Value {
    json!({"id": "p", "method": "pair", "params": {"protocol": 1, "code": code,
           "device": {"name": "Galaxy", "platform": "android"}}})
}

fn open_preview() -> Value {
    json!({"id": "v", "method": "open_preview", "params": {"agentId": "a1", "previewId": "p1"}})
}

/// The screen: allow the next phone that asks with `code`.
fn approve(asked: async_channel::Receiver<Ask>, code: &'static str) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let ask = asked.recv_blocking().unwrap();
        assert_eq!(ask.code, code);
        ask.answer.send(true).unwrap();
    })
}

fn wait_for(relay: &Relay, status: RelayStatus) {
    let until = Instant::now() + Duration::from_secs(5);
    while relay.status() != status {
        assert!(Instant::now() < until, "still {:?}", relay.status());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Open a QR with `code` as the screen would: its admission key and seed.
fn show_qr(shared: &Shared, keys: &Keys, code: &str) -> (String, [u8; 32]) {
    let (url, invitation) =
        invite("127.0.0.1", &keys.route(), &keys.noise_public, code.into()).unwrap();
    let admission = invitation.admission.clone();
    *lock(&shared.relay.invitation) = Some(invitation);
    shared.relay.changed();
    let (_, seed) = url.split_once("&invite=").unwrap();
    let (seed, _) = seed.split_once('&').unwrap();
    let seed = URL_SAFE_NO_PAD.decode(seed).unwrap().try_into().unwrap();
    (admission, seed)
}

fn revoke(shared: &Shared, store: &Path, id: &str) {
    assert_eq!(devices::remove(store, id), Ok(true));
    shared.revoke(id.to_owned());
    shared.relay.changed();
}

/// The desktop's side of `ws` ends within `within`, sending nothing more.
fn leaves_within<S: std::io::Read + std::io::Write>(ws: &mut WebSocket<S>, within: Duration) {
    let started = Instant::now();
    loop {
        match ws.read() {
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Ok(message @ (Message::Text(_) | Message::Binary(_))) => {
                panic!("expected the desktop to leave, got {message:?}")
            }
            _ => break,
        }
    }
    let elapsed = started.elapsed();
    assert!(elapsed < within, "the desktop left after {elapsed:?}");
}

#[test]
fn a_qr_pairs_once_over_noise_and_binds_hello_to_that_phone() {
    let dir = folder("relay-pair");
    let store = dir.join("remote-devices.json");
    let (shared, asked, others) = shared();
    let keys = Keys::generate();
    let (invited, seed) = show_qr(&shared, &keys, "relay-code");
    assert_eq!(
        invited,
        hex(SigningKey::from_bytes(&seed).verifying_key().as_bytes())
    );
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();

    // The open QR's invited admission key is the registered phone.
    let (ws, phone) = admit(&listener);
    assert_eq!(phone, invited);
    wait_for(&relay, RelayStatus::Waiting);
    let phone_key = keypair();
    let mut phone = Phone::open(ws, &keys, &phone_key);
    wait_for(&relay, RelayStatus::Connected);
    // Nothing but pair or hello before authentication.
    phone.send(json!({"id": "1", "method": "list_agents"}));
    assert_eq!(phone.reply()["error"]["code"], "unauthorized");
    let screen = approve(asked, "relay-code");
    phone.send(pair("relay-code"));
    let paired = phone.reply();
    screen.join().unwrap();
    let token = paired["result"]["token"].as_str().unwrap().to_owned();
    let id = paired["result"]["device"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(paired["result"]["desktop"]["name"], "Osdy's Mac");
    let saved = devices::read(&store).unwrap();
    assert_eq!(
        saved.find(&relay_token_hash(&token)).unwrap().relay,
        Some(RelayKeys {
            noise: hex(&phone_key.public),
            admission: invited.clone(),
        })
    );
    // A version without the relay looks only for this, on a direct route.
    assert!(saved.find(&token_hash(&token)).is_none());
    // Requests reach the desktop; a preview's proxy is refused before it.
    phone.send(json!({"id": "2", "method": "list_agents"}));
    assert_eq!(
        phone.reply(),
        json!({"id": "2", "result": {"workspaces": [], "groups": []}})
    );
    phone.send(json!({"id": "3", "method": "list_previews", "params": {"agentId": "a1"}}));
    let previews = phone.reply();
    assert_eq!(
        previews["result"]["previews"].as_array().map(Vec::len),
        Some(1),
        "{previews}"
    );
    phone.send(open_preview());
    assert_eq!(
        phone.reply(),
        json!({"id": "v", "error": {"code": "unsupported", "message": "Previews are not available over Relay"}})
    );
    assert_eq!(others.load(Ordering::Relaxed), 0);
    // The answered QR closes; the phone leaves.
    shared.relay.close();
    drop(phone);

    // Registering again names the approved phone; the same phone says hello.
    let (ws, phone) = admit(&listener);
    assert_eq!(phone, invited);
    let mut phone = Phone::open(ws, &keys, &phone_key);
    phone.send(hello(&token));
    assert_eq!(phone.reply()["result"]["device"]["id"], json!(id));
    drop(phone);

    // Its token opens nothing with another Noise key.
    let (ws, _) = admit(&listener);
    let mut stranger = Phone::open(ws, &keys, &keypair());
    stranger.send(hello(&token));
    assert_eq!(stranger.reply()["error"]["code"], "unauthorized");
    assert_eq!(stranger.closed_with(), 4001);
    drop(stranger);

    // Nor does a token paired directly, whatever the key.
    let (ws, _) = admit(&listener);
    let mut direct = Phone::open(ws, &keys, &phone_key);
    direct.send(hello("secret"));
    assert_eq!(direct.reply()["error"]["code"], "unauthorized");
    assert_eq!(direct.closed_with(), 4001);
    drop(direct);

    // Revoking closes the session and registers no phone.
    let (ws, _) = admit(&listener);
    let mut phone = Phone::open(ws, &keys, &phone_key);
    phone.send(hello(&token));
    assert_eq!(phone.reply()["result"]["device"]["id"], json!(id));
    revoke(&shared, &store, &id);
    assert_eq!(phone.closed_with(), 4001);
    drop(phone);
    let (_ws, phone) = admit(&listener);
    assert_eq!(phone, "-");
    drop(relay);
}

#[test]
fn a_new_relay_phone_replaces_the_old_one() {
    let old_key = keypair();
    let old_admission = "11".repeat(32);
    let dir = relay_folder("relay-replace", &old_key.public, &old_admission);
    let store = dir.join("remote-devices.json");
    let (shared, asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    let (_waiting, phone) = admit(&listener);
    assert_eq!(phone, old_admission);
    wait_for(&relay, RelayStatus::Waiting);

    let (invited, _) = show_qr(&shared, &keys, "new-code");
    let (ws, phone) = admit(&listener);
    assert_eq!(phone, invited);
    let mut new = Phone::open(ws, &keys, &keypair());
    let screen = approve(asked, "new-code");
    new.send(pair("new-code"));
    let paired = new.reply();
    screen.join().unwrap();
    let id = paired["result"]["device"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let saved = devices::read(&store).unwrap();
    let ids: Vec<&str> = saved.devices.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["d1", id.as_str()], "only the relay phone is replaced");
    assert!(lock(&shared.revoked).contains("r1"));
    shared.relay.close();
    drop(new);

    // The old phone's token opens nothing any more.
    let (ws, phone) = admit(&listener);
    assert_eq!(phone, invited);
    let mut old = Phone::open(ws, &keys, &old_key);
    old.send(hello("relay-token"));
    assert_eq!(old.reply()["error"]["code"], "unauthorized");
    drop(old);
    let (_waiting, _) = admit(&listener);

    // Revoking the replacement leaves none: the old one stays off.
    revoke(&shared, &store, &id);
    let (_ws, phone) = admit(&listener);
    assert_eq!(phone, "-");
    drop(relay);
}

#[test]
fn a_refused_key_has_its_own_status_and_waits_before_trying_again() {
    let dir = folder("relay-401");
    let (shared, _asked, _) = shared();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, Keys::generate(), identity(&dir, &shared)).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let mut request = [0; 4096];
    let length = stream.read(&mut request).unwrap();
    assert!(request[..length].starts_with(b"GET /v1/desktop/"));
    stream
        .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    wait_for(&relay, RelayStatus::Refused);
    let refused = Instant::now();
    let (_ws, _) = admit(&listener);
    assert!(refused.elapsed() >= Duration::from_millis(800));
    wait_for(&relay, RelayStatus::Waiting);
}

#[test]
fn another_copy_taking_the_route_over_backs_this_one_off() {
    let dir = folder("relay-replaced");
    let (shared, _asked, _) = shared();
    let (listener, access) = fake_relay();
    let _relay = Relay::start(access, Keys::generate(), identity(&dir, &shared)).unwrap();
    let (mut ws, _) = admit(&listener);
    for seconds in [1, 2] {
        let replaced = Instant::now();
        ws.close(Some(CloseFrame {
            code: CloseCode::from(4409),
            reason: "replaced".into(),
        }))
        .unwrap();
        (ws, _) = admit(&listener);
        let waited = replaced.elapsed();
        assert!(waited >= Duration::from_secs(seconds), "{waited:?}");
    }
}

#[test]
fn an_unexpected_answer_while_registering_ends_the_connection() {
    let dir = folder("relay-malformed");
    let store = dir.join("remote-devices.json");
    let before = std::fs::read(&store).unwrap();
    let (shared, asked, others) = shared();
    // How far the relay plays along, and what it sends then.
    let cases: [(&str, Message); 9] = [
        ("challenge", Message::binary(vec![1; 31])),
        ("challenge", Message::text("registered")),
        ("registered", Message::text("busy")),
        ("registered", Message::binary(b"registered".to_vec())),
        ("waiting", Message::text(format!("ready {NONCE}"))),
        ("waiting", Message::binary(vec![1])),
        ("ready", Message::text("ready 0011")),
        ("ready", Message::binary(vec![0; 16])),
        ("handshake", Message::text(hello("secret").to_string())),
    ];
    for (stage, message) in cases {
        let (listener, access) = fake_relay();
        let relay = Relay::start(access, Keys::generate(), identity(&dir, &shared)).unwrap();
        let mut ws = if matches!(stage, "challenge" | "registered") {
            let (mut ws, _, _) = upgrade(&listener);
            text(&mut ws);
            if stage == "registered" {
                ws.send(Message::binary(vec![7; 32])).unwrap();
                binary(&mut ws);
            }
            ws
        } else {
            admit(&listener).0
        };
        match stage {
            "ready" => {
                ws.send(Message::text("incoming")).unwrap();
                assert_eq!(text(&mut ws), "accept");
            }
            "handshake" => open_circuit(&mut ws),
            _ => {}
        }
        ws.send(message).unwrap();
        leaves_within(&mut ws, Duration::from_secs(2));
        wait_for(&relay, RelayStatus::Unreachable);
    }
    assert!(asked.is_empty());
    assert_eq!(others.load(Ordering::Relaxed), 0);
    assert_eq!(std::fs::read(&store).unwrap(), before);
}

#[test]
fn a_handshake_with_data_or_for_another_circuit_opens_nothing() {
    let dir = folder("relay-early");
    let store = dir.join("remote-devices.json");
    let before = std::fs::read(&store).unwrap();
    let (shared, asked, others) = shared();
    *lock(&shared.pairing) = Some(Pairing::open("direct-code".into(), now_ms()));
    let other_nonce = "ffeeddccbbaa99887766554433221100";
    for (nonce, payload) in [
        (NONCE, pair("direct-code").to_string()),
        (other_nonce, String::new()),
    ] {
        let keys = Keys::generate();
        let (listener, access) = fake_relay();
        let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
        let (mut ws, _) = admit(&listener);
        open_circuit(&mut ws);
        let prologue = format!("relay-v1/{}/ready {nonce}", keys.route());
        let mut state = initiator(&keypair().private, &keys.noise_public, &prologue);
        let mut buffer = vec![0; MAX_MESSAGE];
        let length = state
            .write_message(payload.as_bytes(), &mut buffer)
            .unwrap();
        ws.send(Message::binary(buffer[..length].to_vec())).unwrap();
        leaves_within(&mut ws, Duration::from_secs(2));
        drop(relay);
    }
    assert!(asked.is_empty());
    assert_eq!(others.load(Ordering::Relaxed), 0);
    assert_eq!(std::fs::read(&store).unwrap(), before);
}

#[test]
fn anything_but_the_phones_records_ends_the_circuit() {
    let phone_key = keypair();
    let dir = relay_folder("relay-injected", &phone_key.public, &"11".repeat(32));
    let store = dir.join("remote-devices.json");
    let before = std::fs::read(&store).unwrap();
    let (shared, asked, others) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    let hello_as_r1 = || {
        let (ws, _) = admit(&listener);
        let mut phone = Phone::open(ws, &keys, &phone_key);
        phone.send(hello("relay-token"));
        assert_eq!(phone.reply()["result"]["device"]["id"], "r1");
        phone
    };
    let request = json!({"id": "g", "method": "get_profiles", "params": {"agentId": "a1"}});
    for injected in [
        // What a relay could try: plain JSON as text or binary, a message
        // over the limit, and an empty one.
        Message::text(request.to_string()),
        Message::binary(request.to_string().into_bytes()),
        Message::binary(vec![0; MAX_MESSAGE + 1]),
        Message::binary(Vec::new()),
    ] {
        let mut phone = hello_as_r1();
        let _ = phone.ws.send(injected);
        leaves_within(&mut phone.ws, Duration::from_secs(2));
    }
    // A replayed message.
    let mut phone = hello_as_r1();
    let mut message = vec![0; MAX_MESSAGE];
    let length = phone
        .noise
        .write_message(&relay::pong_record(), &mut message)
        .unwrap();
    message.truncate(length);
    for _ in 0..2 {
        phone.ws.send(Message::binary(message.clone())).unwrap();
    }
    leaves_within(&mut phone.ws, Duration::from_secs(2));
    assert!(asked.is_empty());
    assert_eq!(others.load(Ordering::Relaxed), 0);
    assert_eq!(std::fs::read(&store).unwrap(), before);
    drop(relay);
}

#[test]
fn only_the_circuits_own_qr_pairs_on_it() {
    let dir = folder("relay-stale-qr");
    let store = dir.join("remote-devices.json");
    let before = std::fs::read(&store).unwrap();
    let (shared, asked, _) = shared();
    let keys = Keys::generate();
    *lock(&shared.pairing) = Some(Pairing::open("direct-code".into(), now_ms()));
    show_qr(&shared, &keys, "first");
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    // The QR is replaced while its circuit is open: the circuit can't spend
    // the new one's code, nor a direct QR's.
    let (ws, _) = admit(&listener);
    let mut phone = Phone::open(ws, &keys, &keypair());
    wait_for(&relay, RelayStatus::Connected);
    show_qr(&shared, &keys, "second");
    phone.send(pair("second"));
    // Not `reply`: a pairing let through waits for an answer from the screen.
    phone
        .ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert_eq!(phone.reply()["error"]["code"], "pairing_expired");
    assert_eq!(phone.closed_with(), 4002);
    drop(phone);
    let (ws, _) = admit(&listener);
    let mut phone = Phone::open(ws, &keys, &keypair());
    phone.send(pair("direct-code"));
    assert_eq!(phone.reply()["error"]["code"], "pairing_expired");
    assert_eq!(phone.closed_with(), 4002);
    assert!(asked.is_empty());
    assert_eq!(std::fs::read(&store).unwrap(), before);
    drop(relay);
}

#[test]
fn a_change_or_stopping_ends_any_wait_at_once() {
    let dir = folder("relay-change");
    let (shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    // Waiting for a phone, then a QR opens.
    let (mut waiting, phone) = admit(&listener);
    assert_eq!(phone, "-");
    wait_for(&relay, RelayStatus::Waiting);
    let (invited, _) = show_qr(&shared, &keys, "code");
    leaves_within(&mut waiting, Duration::from_millis(800));
    // Waiting for its handshake, then the QR closes.
    let (mut opening, phone) = admit(&listener);
    assert_eq!(phone, invited);
    open_circuit(&mut opening);
    shared.relay.close();
    leaves_within(&mut opening, Duration::from_millis(800));
    // Waiting for a challenge, then the route is turned off.
    let (mut upgraded, _, _) = upgrade(&listener);
    assert_eq!(text(&mut upgraded), format!("register {} -", keys.route()));
    drop(relay);
    leaves_within(&mut upgraded, Duration::from_millis(800));
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(listener.accept().is_err(), "it came back after stopping");
}

#[test]
fn a_registration_pings_the_relay_and_leaves_a_silent_one() {
    let (listener, access) = fake_relay();
    let stop = AtomicBool::new(false);
    let stale = || stop.load(Ordering::Relaxed);
    let opening = Opening { stale: &stale };
    let (ping, silence) = (Duration::from_millis(300), Duration::from_millis(900));
    std::thread::scope(|scope| {
        // It answers pings (reading does): the wait outlasts the silence.
        let relay = scope.spawn(|| {
            let (mut ws, _, _) = upgrade(&listener);
            ws.get_ref()
                .set_read_timeout(Some(Duration::from_millis(100)))
                .unwrap();
            let started = Instant::now();
            let mut pings = 0;
            while started.elapsed() < silence * 2 {
                pings += usize::from(matches!(ws.read(), Ok(Message::Ping(_))));
            }
            ws.send(Message::text("incoming")).unwrap();
            (ws, pings)
        });
        let mut ws = opening.connect(&access, "r").unwrap().unwrap();
        assert_eq!(opening.incoming(&mut ws, ping, silence), Ok(Some(())));
        assert!(relay.join().unwrap().1 >= 3);
        // It says nothing, like a socket whose network is gone.
        let relay = scope.spawn(|| upgrade(&listener));
        let mut ws = opening.connect(&access, "r").unwrap().unwrap();
        let _silent = relay.join().unwrap();
        let started = Instant::now();
        scope.spawn(|| {
            // A wait that never ends fails the test instead of hanging it.
            std::thread::sleep(silence * 3);
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(
            opening.incoming(&mut ws, ping, silence),
            Err(RelayStatus::Unreachable)
        );
        assert!(started.elapsed() >= silence);
    });
}

#[test]
fn a_qr_and_the_paired_phone_never_both_get_the_circuit() {
    let old_key = keypair();
    let dir = relay_folder("relay-publish", &old_key.public, &"11".repeat(32));
    let (shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    // The phone enters its session while a QR is being drawn: no QR.
    let (ws, _) = admit(&listener);
    wait_for(&relay, RelayStatus::Waiting);
    let (_, invitation) = relay.invite("late".into()).unwrap();
    let mut old = Phone::open(ws, &keys, &old_key);
    wait_for(&relay, RelayStatus::Connected);
    assert!(!relay.publish(&shared, invitation));
    assert!(lock(&shared.relay.invitation).is_none());
    old.send(hello("relay-token"));
    assert_eq!(old.reply()["result"]["device"]["id"], "r1");
    drop(old);
    // The QR opens while the phone is still coming in: no session.
    let (mut ws, _) = admit(&listener);
    wait_for(&relay, RelayStatus::Waiting);
    open_circuit(&mut ws);
    let (_, invitation) = relay.invite("first".into()).unwrap();
    let invited = invitation.admission.clone();
    assert!(relay.publish(&shared, invitation));
    leaves_within(&mut ws, Duration::from_secs(2));
    assert!(!relay.has_authenticated_connections());
    let (_ws, phone) = admit(&listener);
    assert_eq!(phone, invited);
    drop(relay);
}

#[test]
fn a_trickle_of_fragments_cannot_outlive_revocation() {
    let phone_key = keypair();
    let dir = relay_folder("relay-trickle", &phone_key.public, &"11".repeat(32));
    let (shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    let (ws, _) = admit(&listener);
    let mut phone = Phone::open(ws, &keys, &phone_key);
    phone.send(hello("relay-token"));
    assert_eq!(phone.reply()["result"]["device"]["id"], "r1");
    let stream = phone.ws.get_ref();
    stream
        .set_read_timeout(Some(Duration::from_millis(10)))
        .unwrap();
    shared.revoke("r1".into());
    let started = Instant::now();
    let closed = loop {
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "still open while fragments trickle"
        );
        // One byte of a frame that never ends, faster than a tick.
        if phone.send_record(&[1, b' ']).is_err() {
            break None;
        }
        match phone.ws.read() {
            Ok(Message::Binary(bytes)) => {
                let mut record = vec![0; bytes.len()];
                let length = phone.noise.read_message(&bytes, &mut record).unwrap();
                let record = phone.inbound.push(&record[..length]).unwrap();
                if let Some(Record::Close(code, _)) = record {
                    break Some(code);
                }
            }
            Ok(_) => {}
            Err(error) if idle(&error) => {}
            Err(_) => break None,
        }
    };
    assert_eq!(closed, Some(4001));
    drop(relay);
}

#[test]
fn an_unfinished_frame_cannot_outlive_turning_off() {
    let phone_key = keypair();
    let dir = relay_folder("relay-unfinished", &phone_key.public, &"11".repeat(32));
    let (shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let relay = Relay::start(access, keys.clone(), identity(&dir, &shared)).unwrap();
    let (ws, _) = admit(&listener);
    let mut phone = Phone::open(ws, &keys, &phone_key);
    phone.send(hello("relay-token"));
    assert_eq!(phone.reply()["result"]["device"]["id"], "r1");
    let mut stream = phone.ws.get_ref().try_clone().unwrap();
    // A binary frame declaring 1000 bytes, slowly.
    stream.write_all(&[0x82, 126, 0x03, 0xE8]).unwrap();
    let mut writer = stream.try_clone().unwrap();
    std::thread::spawn(move || {
        while writer.write_all(b"x").is_ok() {
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    std::thread::sleep(Duration::from_millis(500));
    drop(relay);
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut buffer = [0; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                if !idle(&tungstenite::Error::Io(error)) {
                    break;
                }
            }
        }
        assert!(Instant::now() < deadline, "still reading the frame");
    }
}

/// A TLS 1.2 server's messages up to its `ServerHelloDone`, with a
/// self-signed certificate for `localhost`. Enough for a client to judge
/// the certificate, and no more: its key exchange isn't signed.
fn self_signed_flight() -> Vec<u8> {
    const CERTIFICATE: &str = "\
        MIIBcTCCARegAwIBAgIUY4rJPCYrPMLDC3QOG38uv9HWMyMwCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJ\
        bG9jYWxob3N0MCAXDTI2MTIyOTIyMDgyOFoYDzIxMjYxMjA1MjIwODI4WjAUMRIwEAYDVQQDDAlsb2Nh\
        bGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASbJgDHAXpOfkY9QgBQ/AOo7AM4dwXe4BX5Ymyk\
        QqspxMdlYBDleXEPs/oEQKlTm8UD043Dp5iOlPs+DuN7i6azo0UwQzAdBgNVHQ4EFgQU6w6pG69rhUnm\
        gyMDQpSuz7eZdEswFAYDVR0RBA0wC4IJbG9jYWxob3N0MAwGA1UdEwEB/wQCMAAwCgYIKoZIzj0EAwID\
        SAAwRQIhAOa1ycBlHvzILXu4Uab5Cc43jbE6h0RRCFxDeXuRxeLSAiBA55qYW7qCOXmfUnpcm/D8400Y\
        gnNJ5fTzH1LV7XjhMA==";
    let certificate = base64::engine::general_purpose::STANDARD
        .decode(CERTIFICATE)
        .unwrap();
    let length = |bytes: &[u8]| (bytes.len() as u32).to_be_bytes()[1..].to_vec();
    let message = |kind: u8, body: &[u8]| [&[kind][..], &length(body), body].concat();
    // TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256, no session, no compression.
    let hello = [&[3, 3][..], &[7; 32], &[0, 0xc0, 0x2b, 0]].concat();
    let certificate = [&length(&certificate)[..], &certificate].concat();
    let certificates = [&length(&certificate)[..], &certificate].concat();
    // X25519, with a made-up key and an ecdsa_secp256r1_sha256 signature.
    let exchange = [&[3, 0, 0x1d, 32][..], &[9; 32], &[4, 3, 0, 8], &[1; 8]].concat();
    let messages = [
        message(2, &hello),
        message(11, &certificates),
        message(12, &exchange),
        message(14, &[]),
    ]
    .concat();
    let size = (messages.len() as u16).to_be_bytes();
    [&[22, 3, 3][..], &size, &messages].concat()
}

#[test]
fn an_untrusted_certificate_is_refused_before_anything_is_sent() {
    let dir = folder("relay-tls");
    let (shared, _asked, _) = shared();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let access = Access::parse(&format!("https://localhost:{port}/#{KEY}")).unwrap();
    let relay = Relay::start(access, Keys::generate(), identity(&dir, &shared)).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let record = |stream: &mut TcpStream| {
        let mut header = [0; 5];
        stream.read_exact(&mut header).unwrap();
        let mut body = vec![0; u16::from_be_bytes([header[3], header[4]]).into()];
        stream.read_exact(&mut body).unwrap();
        (header[0], body)
    };
    assert_eq!(record(&mut stream).0, 22, "a TLS ClientHello");
    stream.write_all(&self_signed_flight()).unwrap();
    // A fatal `unknown_ca` alert, and nothing else.
    assert_eq!(record(&mut stream), (21, vec![2, 48]));
    assert_eq!(stream.read(&mut [0]).unwrap_or(0), 0);
    wait_for(&relay, RelayStatus::Unreachable);
}

#[test]
fn a_stored_noise_key_must_match_its_private_key() {
    let admission = Keys::new_admission().unwrap();
    let noise = Keys::new_noise().unwrap();
    assert!(Keys::from_items(&admission, &noise).is_some());
    let mut pinned = noise.clone();
    pinned[32] ^= 1;
    assert!(Keys::from_items(&admission, &pinned).is_none());
    assert!(Keys::from_items(&admission, &noise[..63]).is_none());
    assert!(Keys::from_items(&admission[..31], &noise).is_none());
}

#[test]
fn a_copy_with_its_own_data_folder_has_its_own_identity() {
    assert_eq!(
        items(None),
        [
            "osdy-code-desktop-relay://admission",
            "osdy-code-desktop-relay://noise"
        ]
    );
    let names: HashSet<String> = [None, Some("/tmp/a"), Some("/tmp/b")]
        .into_iter()
        .flat_map(|folder| items(folder.map(Path::new)))
        .collect();
    assert_eq!(names.len(), 6, "{names:?}");
}

#[gpui::test]
fn only_an_authenticated_session_keeps_the_computer_awake(cx: &mut gpui::TestAppContext) {
    use super::super::Bridge;
    use std::cell::Cell;

    let phone_key = keypair();
    let dir = relay_folder("relay-awake", &phone_key.public, &"11".repeat(32));
    // The worker uses a separate Shared so it doesn't wake GPUI's test scheduler.
    let (worker_shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let events = Rc::new(Cell::new((0, 0)));
    cx.update(|cx| {
        let mut bridge = Bridge::new(cx);
        bridge.awake_events = Some(events.clone());
        bridge.enabled = Some(Arc::new(()));
        let identity = identity(&dir, &worker_shared);
        bridge.relay = Some(Relay::start(access, keys.clone(), identity).unwrap());
        cx.set_global(bridge);
    });
    let sync = |cx: &mut gpui::TestAppContext| {
        cx.update(|cx| {
            let changed = &cx.global::<Bridge>().shared.changed;
            changed.try_send(Change::Connections).unwrap()
        });
        cx.run_until_parked();
    };
    let (ws, _) = admit(&listener);
    sync(cx);
    assert_eq!(events.get(), (0, 0), "a waiting registration is idle");
    let mut phone = Phone::open(ws, &keys, &phone_key);
    sync(cx);
    assert_eq!(events.get(), (0, 0), "an unauthenticated circuit is idle");
    phone.send(hello("relay-token"));
    assert_eq!(phone.reply()["result"]["device"]["id"], "r1");
    assert!(
        worker_shared.is_connected("r1"),
        "a push would reach it too"
    );
    sync(cx);
    assert_eq!(events.get(), (1, 0));
    drop(phone);
    let until = Instant::now() + Duration::from_secs(5);
    while worker_shared.is_connected("r1") {
        assert!(Instant::now() < until, "the session never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    sync(cx);
    assert_eq!(events.get(), (1, 1));
}

#[gpui::test]
fn the_bridge_shows_a_relay_qr_and_takes_its_answer(cx: &mut gpui::TestAppContext) {
    use super::super::{
        Bridge, Status, answer_ask, open_pairing, pairing_url, pending_ask, status,
    };
    use gentle_core::remote::protocol::{DeviceInfo, Platform};

    let dir = folder("relay-qr");
    // As above: the worker's own Shared, which the bridge's QR doesn't reach.
    let (worker_shared, _asked, _) = shared();
    let keys = Keys::generate();
    let (listener, access) = fake_relay();
    let host = access.host().replace(':', "%3A");
    let relay = Relay::start(access, keys.clone(), identity(&dir, &worker_shared)).unwrap();
    cx.update(|cx| {
        let mut bridge = Bridge::new(cx);
        bridge.relay = Some(relay);
        cx.set_global(bridge);
        // Not waiting for a phone yet: no QR.
        open_pairing(cx);
        assert!(pairing_url(cx).is_none());
    });
    let (_ws, _) = admit(&listener);
    cx.update(|cx| {
        let relay = cx.global::<Bridge>().relay.as_ref().unwrap();
        wait_for(relay, RelayStatus::Waiting);
    });
    for allow in [true, false] {
        let response = cx.update(|cx| {
            assert_eq!(status(cx), Status::Relay(RelayStatus::Waiting));
            open_pairing(cx);
            let url = pairing_url(cx).expect("a QR").to_owned();
            let expected = format!(
                "osdy-remote://relay?v=1&relay={host}&route={}&key={}&invite=",
                keys.route(),
                URL_SAFE_NO_PAD.encode(keys.noise_public)
            );
            assert!(url.starts_with(&expected), "{url}");
            let (_, code) = url.split_once("&code=").unwrap();
            assert_eq!(URL_SAFE_NO_PAD.decode(code).unwrap().len(), 32);
            let shared = &cx.global::<Bridge>().shared;
            assert!(lock(&shared.pairing).is_none(), "not a direct code");
            let (answer, response) = mpsc::channel();
            let device = DeviceInfo {
                name: "Galaxy".into(),
                platform: Platform::Android,
            };
            let ask = Ask {
                code: code.to_owned(),
                device,
                answer,
            };
            assert!(shared.asks.try_send(ask).is_ok());
            response
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(pending_ask(cx).is_some());
            let shared = cx.global::<Bridge>().shared.clone();
            let before = shared.relay.generation.load(Ordering::Relaxed);
            answer_ask(allow, cx);
            assert!(pairing_url(cx).is_none());
            assert!(lock(&shared.relay.invitation).is_none());
            assert_eq!(shared.relay.generation.load(Ordering::Relaxed), before + 1);
        });
        assert_eq!(response.try_recv(), Ok(allow));
    }
}

/// A synthetic phone's admission (W1, W2) on a real relay: `connect`, signed
/// with `seed`. The circuit's nonce, or `None` when it wasn't let in.
fn phone_connects(access: &Access, route: &str, seed: &[u8; 32]) -> Option<(Socket, String)> {
    let url = access.url(route).replace("/v1/desktop/", "/v1/phone/");
    let (mut ws, _) = tungstenite::connect(url).unwrap();
    tcp(&ws)
        .unwrap()
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = format!("connect {route}");
    ws.send(Message::text(request.clone())).unwrap();
    let Ok(Message::Binary(challenge)) = ws.read() else {
        return None;
    };
    let signature = SigningKey::from_bytes(seed).sign(&relay::proof(&request, &challenge));
    ws.send(Message::binary(signature.to_bytes().to_vec()))
        .unwrap();
    match ws.read() {
        Ok(Message::Text(text)) => match Control::parse(&text) {
            Some(Control::Ready(nonce)) => Some((ws, nonce)),
            other => panic!("expected ready, got {other:?}"),
        },
        _ => None,
    }
}

#[test]
#[ignore = "opt-in: OSDY_RELAY_LINK, a real relay's link"]
fn real_relay_pairs_says_hello_dispatches_and_rejects() {
    let link = std::env::var("OSDY_RELAY_LINK").expect("set OSDY_RELAY_LINK to a relay link");
    let access = Access::parse(&link).expect("OSDY_RELAY_LINK is not a relay link");
    let dir = folder("real-relay");
    let store = dir.join("remote-devices.json");
    let (shared, asked, _) = shared();
    let keys = Keys::generate();
    let route = keys.route();

    // Another key is refused before the upgrade.
    let (origin, _) = link.trim().split_once("/#").unwrap();
    let wrong = Access::parse(&format!("{origin}/#{}", "A".repeat(43))).unwrap();
    let refused = Relay::start(wrong, Keys::generate(), identity(&dir, &shared)).unwrap();
    wait_for(&refused, RelayStatus::Refused);
    drop(refused);

    let (_, seed) = show_qr(&shared, &keys, "relay-code");
    let relay = Relay::start(access.clone(), keys.clone(), identity(&dir, &shared)).unwrap();
    wait_for(&relay, RelayStatus::Waiting);
    let stranger = std::array::from_fn(|i| i as u8 + 1);
    assert!(phone_connects(&access, &route, &stranger).is_none());
    assert_eq!(relay.status(), RelayStatus::Waiting);

    // The invited phone pairs, then its requests reach the desktop.
    let (ws, nonce) = phone_connects(&access, &route, &seed).expect("the invited phone");
    let phone_key = keypair();
    let mut phone = Phone::handshake(ws, &keys, &nonce, &phone_key);
    wait_for(&relay, RelayStatus::Connected);
    let screen = approve(asked, "relay-code");
    phone.send(pair("relay-code"));
    let paired = phone.reply();
    screen.join().unwrap();
    let token = paired["result"]["token"].as_str().unwrap().to_owned();
    let id = paired["result"]["device"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    phone.send(json!({"id": "2", "method": "list_agents"}));
    assert_eq!(phone.reply()["result"]["workspaces"], json!([]));
    phone.send(open_preview());
    assert_eq!(phone.reply()["error"]["code"], "unsupported");
    // A request of several records.
    let id_of_records = "x".repeat(200_000);
    phone.send(json!({"id": id_of_records, "method": "list_agents"}));
    assert!(phone.reply().is_object());
    shared.relay.close();

    // The phone's network changed: connecting again ends the stale circuit
    // (W4) and, once the desktop is back, lets it in.
    assert!(phone_connects(&access, &route, &seed).is_none());
    drop(phone);
    wait_for(&relay, RelayStatus::Waiting);
    let (ws, nonce) = phone_connects(&access, &route, &seed).expect("the approved phone");
    let mut phone = Phone::handshake(ws, &keys, &nonce, &phone_key);
    phone.send(hello(&token));
    assert_eq!(phone.reply()["result"]["device"]["id"], json!(id));

    // Revoked: the session closes and the relay no longer lets it in.
    revoke(&shared, &store, &id);
    assert_eq!(phone.closed_with(), 4001);
    drop(phone);
    wait_for(&relay, RelayStatus::Waiting);
    assert!(phone_connects(&access, &route, &seed).is_none());

    // Another copy with this identity takes the route over; this one backs off.
    let (other_shared, _other_asked, _) = self::shared();
    let other = Relay::start(access, keys, identity(&dir, &other_shared)).unwrap();
    wait_for(&relay, RelayStatus::Unreachable);
    wait_for(&other, RelayStatus::Waiting);
}
