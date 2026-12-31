use super::*;
use crate::{
    bedrock::{
        wire::{self, Packet},
        TestCipher,
    },
    config::Settings,
    nethernet::TestIdentity,
    network::{QueryInfo, Responses},
};
use acacia_raknet::{Client, Config, Event};
use base64::{
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as URL},
    Engine,
};
use openssl::{
    bn::BigNum,
    ecdsa::EcdsaSig,
    pkey::{PKey, Private},
    sha::sha384,
};
use serde_json::Value;
use std::{fs, sync::RwLock};
use tokio::time::timeout;

// Drive the client state machine through a real UDP socket, including timers,
// ACKs and fragmentation, independently of the server's transport adapter.
struct PlayerClient {
    client: Client,
    socket: UdpSocket,
    cipher: Option<TestCipher>,
}
impl PlayerClient {
    async fn event(&mut self) -> Result<Event> {
        let mut buf = [0; 2048];
        loop {
            while let Some(packet) = self.client.poll_transmit(Instant::now()) {
                self.socket.send(&packet).await?;
            }
            if let Some(event) = self.client.poll_event() {
                return Ok(event);
            }
            let next = self.client.poll_timeout().context("no client deadline")?;
            tokio::select! {
                received=self.socket.recv(&mut buf)=>{
                    let n=received?;
                    self.client.handle_datagram(Instant::now(),Bytes::copy_from_slice(&buf[..n]));
                }
                _=tokio::time::sleep_until(next.into())=>self.client.handle_timeout(Instant::now()),
            }
        }
    }
    fn send(&mut self, data: Vec<u8>) -> Result<()> {
        let mut frame = vec![0xfe];
        frame.extend(if let Some(c) = &mut self.cipher {
            c.encrypt(&data)?
        } else {
            data
        });
        assert!(self
            .client
            .send(Bytes::from(frame), Reliability::ReliableOrdered));
        Ok(())
    }
    fn packet(&mut self, p: Packet) -> Result<()> {
        self.send(wire::encode(&[p])?)
    }
    async fn read(&mut self) -> Result<Vec<u8>> {
        let event = self.event().await?;
        let Event::Message(data) = event else {
            anyhow::bail!("unexpected event {event:?}")
        };
        assert_eq!(data[0], 0xfe);
        if let Some(c) = &mut self.cipher {
            c.decrypt(&data[1..])
        } else {
            Ok(data[1..].to_vec())
        }
    }
    async fn batch(&mut self) -> Result<Vec<u8>> {
        wire::decode(&self.read().await?)
    }
}

fn verify_challenge(batch: &[u8], private: &PKey<Private>) -> Result<TestCipher> {
    let (id, mut packet) = wire::split(batch)?.pop().unwrap();
    assert_eq!(id, 3);
    let jwt = packet.string()?;
    packet.end()?;
    let (input, signature) = jwt.rsplit_once('.').unwrap();
    let (header, claims) = input.split_once('.').unwrap();
    let header: Value = serde_json::from_slice(&URL.decode(header)?)?;
    let claims: Value = serde_json::from_slice(&URL.decode(claims)?)?;
    assert_eq!(header["alg"], "ES384");
    let server = PKey::public_key_from_der(&B64.decode(header["x5u"].as_str().unwrap())?)?;
    let sig = URL.decode(signature)?;
    assert_eq!(sig.len(), 96);
    let ec = server.ec_key()?;
    assert!(EcdsaSig::from_private_components(
        BigNum::from_slice(&sig[..48])?,
        BigNum::from_slice(&sig[48..])?
    )?
    .verify(&sha384(input.as_bytes()), &ec)?);
    let salt = B64.decode(claims["salt"].as_str().unwrap())?;
    TestCipher::derive(private, &server, &salt)
}

async fn exchange(bds: Option<std::path::PathBuf>) -> Result<()> {
    let mut s = Settings::parse("xbox-auth=off\nserver-ip=127.0.0.1\nview-distance=2").unwrap();
    s.bds_source = bds;
    let game = Arc::new(Game::new(&s)?);
    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    let cache = Arc::new(RwLock::new(
        Responses::build(&s, &QueryInfo::new(&s), &[], 100).unwrap(),
    ));
    let task = tokio::spawn(listen(
        socket,
        game.clone(),
        100,
        cache,
        [0; 16],
        Some(1200),
    ));
    let socket = UdpSocket::bind("127.0.0.1:0").await?;
    socket.connect(addr).await?;
    let mut remote = PlayerClient {
        socket,
        client: Client::new(Config::new(200), addr, Instant::now()),
        cipher: None,
    };
    assert!(matches!(
        remote.event().await?,
        Event::Connected { mtu: 1200 }
    ));
    remote.send(vec![6, 0xc1, 1, 0, 0, 8, 211])?;
    assert_eq!(
        remote.read().await?,
        [13, 0x8f, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
    );
    let key = std::env::temp_dir().join(format!("ax-rak-{}.key", getrandom::u64().unwrap()));
    let identity = TestIdentity::load(&key, "client".into())?;
    let private = PKey::private_key_from_pem(&fs::read(&key)?)?;
    fs::remove_file(key)?;
    remote.packet(identity.test_login())?;
    let challenge = remote.batch().await?;
    assert!(game.names().is_empty());
    remote.cipher = Some(verify_challenge(&challenge, &private)?);
    remote.packet(Packet::new(4))?;
    let login = remote.batch().await?;
    let packets = wire::split(&login)?;
    assert_eq!(packets[0].0, 2);
    assert_eq!(packets[1].0, 6);
    for (code, label) in [(2, "downloadingfinished"), (3, "resourcepackstackfinished")] {
        let mut response = Packet::new(8);
        response.uint(code);
        response.string(label);
        remote.packet(response)?;
        if code == 2 {
            assert_eq!(wire::split(&remote.batch().await?)?[0].0, 7)
        }
    }
    assert_eq!(remote.read().await?, crate::bedrock::world::BEFORE);
    assert_eq!(wire::split(&remote.batch().await?)?[0].0, 0x0b);
    assert_eq!(remote.read().await?, crate::bedrock::world::AFTER);
    let initial = remote.batch().await?;
    let ids: Vec<_> = wire::split(&initial)?.iter().map(|p| p.0).collect();
    assert!(ids.ends_with(&[0x91, 0x3f]));
    let mut radius = Packet::new(0x45);
    radius.raw(&[4, 2]);
    remote.packet(radius)?;
    let mut chunks = 0;
    let mut ready = false;
    while chunks < 13 {
        for (id, r) in wire::split(&remote.batch().await?)? {
            if id == 0x3a {
                if s.bds_source.is_some() {
                    assert!(r.0.len() > 4096);
                }
                chunks += 1
            }
            if id == 2 && r.0 == [0, 0, 0, 3] {
                ready = true
            }
        }
    }
    assert!(ready);
    let mut ack = Packet::new(0x71);
    ack.uint(1);
    remote.packet(ack)?;
    assert_eq!(wire::split(&remote.batch().await?)?[0].0, 0x27);
    assert_eq!(game.names(), ["Tester"]);
    assert_eq!(game.targeted(None, "kick", "Tester done"), "Kicked Tester");
    assert_eq!(wire::split(&remote.batch().await?)?[0].0, 5);
    assert!(matches!(remote.event().await?, Event::Disconnected(_)));
    assert!(game.names().is_empty());
    task.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires loopback UDP"]
async fn encrypted_raknet_spawn() -> Result<()> {
    timeout(Duration::from_secs(15), exchange(None)).await??;
    Ok(())
}

#[tokio::test]
#[ignore = "requires AXOLOTL_BDS_SOURCE and loopback UDP"]
async fn encrypted_bds_spawn() -> Result<()> {
    let path = std::env::var_os("AXOLOTL_BDS_SOURCE").context("missing BDS source")?;
    timeout(Duration::from_secs(60), exchange(Some(path.into()))).await??;
    Ok(())
}

#[test]
fn receipt_follows_resends_and_fragment_ranges() -> Result<()> {
    use bytes::BytesMut;
    let mut flight = Flight::default();
    for (seq, index) in [(3, 8), (4, 9), (5, 10), (6, 8)] {
        let mut data = BytesMut::new();
        datagram::put_datagram_header(&mut data, seq);
        Frame {
            reliability: Reliability::ReliableOrdered,
            reliable_index: index,
            sequence_index: 0,
            order_index: 0,
            order_channel: 0,
            split: None,
            body: Bytes::from_static(b"test"),
        }
        .encode(&mut data);
        flight.observe(&data.freeze())?;
    }
    let (sender, mut wait) = oneshot::channel();
    flight.receipt = Some(sender);
    let mut ack = BytesMut::new();
    datagram::encode_acks(&mut ack, FLAG_ACK, &[3, 4, 5], 1492);
    flight.acknowledge(&ack);
    assert!(wait.try_recv().is_err());
    assert_eq!(flight.frames.len(), 1);
    ack.clear();
    datagram::encode_acks(&mut ack, FLAG_ACK, &[6], 1492);
    flight.acknowledge(&ack);
    assert_eq!(wait.try_recv(), Ok(()));
    assert!(flight.frames.is_empty() && flight.sent.is_empty());
    Ok(())
}
