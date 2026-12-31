//! Derived from NetherNet, Copyright (C) 2026 Axolotl Team, LGPL-3.0-or-later.
//! Axolotl-PM NetherNet transport, protocol reference axolotl-pm/nethernet 0.4.0.
mod channel;
mod config;
mod http;
mod identity;
mod info;
mod lan;
mod mux;
mod peer;
mod sdp;

use crate::{config::Settings, network::QueryInfo};
use anyhow::{ensure, Context, Result};
pub use config::File as Config;
use config::Options;
use identity::Identity;
#[cfg(test)]
pub(crate) use identity::Identity as TestIdentity;
use info::Info;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::{
    net::{TcpSocket, UdpSocket},
    runtime::Runtime,
    sync::{watch, Semaphore},
};
use webrtc::{
    api::{
        setting_engine::{SctpMaxMessageSize, SettingEngine},
        APIBuilder, API,
    },
    ice::{
        udp_mux::UDPMux,
        udp_network::{EphemeralUDP, UDPNetwork},
    },
    peer_connection::configuration::RTCConfiguration,
};

struct Hub {
    mux: Option<Arc<mux::Mux>>,
    api: API,
    rtc: RTCConfiguration,
    identity: Identity,
    info: RwLock<Info>,
    online: bool,
    game: Arc<crate::bedrock::Game>,
    profile: u8,
    mtu: usize,
    advertised: Vec<IpAddr>,
    capacity: Arc<Semaphore>,
    pending: Mutex<HashMap<IpAddr, usize>>,
    stop: watch::Sender<bool>,
}

pub struct Service {
    hub: Option<Arc<Hub>>,
    game: Arc<crate::bedrock::Game>,
    runtime: Runtime,
}

fn domain(motd: &str) -> String {
    let mut text = String::new();
    let mut chars = motd.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            text.push(c)
        }
    }
    if text.is_empty() {
        "Axolotl-PM".into()
    } else {
        text
    }
}

impl Hub {
    async fn new(
        s: &Settings,
        q: &QueryInfo,
        o: &Options,
        game: Arc<crate::bedrock::Game>,
    ) -> Result<Arc<Self>> {
        let rtc = RTCConfiguration {
            ice_servers: o.servers()?,
            ..Default::default()
        };
        let range = o.range()?;
        let mtu = o.mtu.unwrap_or(1200);
        ensure!(
            (620..=4144).contains(&mtu),
            "NetherNet MTU outside 620..4144"
        );
        let mut se = SettingEngine::default();
        se.detach_data_channels();
        se.set_receive_mtu(mux::MAX_DATAGRAM);
        se.set_sctp_max_message_size_can_send(SctpMaxMessageSize::Bounded(262144));
        let ip = s.ip;
        if !ip.is_unspecified() {
            se.set_include_loopback_candidate(ip.is_loopback());
            se.set_ip_filter(Box::new(move |addr| addr == ip));
        }
        let mut mux = None;
        if o.ice_udp_mux {
            let port = range.filter(|(lo, hi)| lo == hi).map_or(0, |(lo, _)| lo);
            let socket = UdpSocket::bind((ip, port)).await?;
            let shared = mux::Mux::new(socket);
            shared.configure_ice(&mut se)?;
            mux = Some(shared);
        } else if let Some((lo, hi)) = range {
            se.set_udp_network(UDPNetwork::Ephemeral(EphemeralUDP::new(lo, hi)?));
        }
        let path = o
            .key_file
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("nethernet.key"));
        let name = o
            .identity_domain
            .clone()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| domain(&s.motd));
        let identity = Identity::load(path, name)
            .with_context(|| format!("NetherNet identity {}", path.display()))?;
        let profile = match o
            .sctp_recovery_profile
            .as_deref()
            .unwrap_or("fast")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "conservative" => 0,
            "balanced" => 2,
            "fast" => 1,
            _ => {
                eprintln!("Unknown sctp-recovery-profile, using fast");
                1
            }
        };
        let nonce = getrandom::u64().map_err(|e| anyhow::anyhow!(e.to_string()))?;
        Ok(Arc::new(Self {
            mux,
            api: APIBuilder::new().with_setting_engine(se).build(),
            rtc,
            identity,
            profile,
            mtu,
            online: s.online,
            game,
            info: RwLock::new(Info::new(s, q, nonce)),
            advertised: o.advertise_addresses.clone().unwrap_or_default(),
            capacity: Arc::new(Semaphore::new(256)),
            pending: Mutex::default(),
            stop: watch::channel(false).0,
        }))
    }
}

impl Service {
    pub fn start(
        s: &Settings,
        q: &QueryInfo,
        options: Option<&Options>,
        player: crate::bedrock::PlayerOptions,
        plugins: &[String],
        listeners: Vec<crate::plugins::Listener>,
        running: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let generator = crate::bedrock::prepare_bds(s, running)?;
        let mut game = crate::bedrock::Game::new(s)?;
        game.set_plugins(plugins);
        game.listeners = listeners;
        game.open_world(generator)?;
        game.open_profiles(std::path::Path::new("players"), player)?;
        let game = Arc::new(game);
        let hub = runtime.block_on(async {
            let Some(o) = options else {
                return Ok::<_, anyhow::Error>(None);
            };
            let http = http::Config::new(&o.builtin_signaling)?;
            let hub = Hub::new(s, q, o, game.clone()).await?;
            let port = match o.builtin_signaling.port {
                0 => s.port,
                v => v,
            };
            let mut endpoints = vec![SocketAddr::from((s.ip, port))];
            if s.ipv6 {
                endpoints.push((s.ip6, port).into());
            }
            for addr in endpoints {
                let socket = if addr.is_ipv4() {
                    TcpSocket::new_v4()?
                } else {
                    let socket = TcpSocket::new_v6()?;
                    socket2::SockRef::from(&socket).set_only_v6(true)?;
                    socket
                };
                socket.set_reuseaddr(true)?;
                socket
                    .bind(addr)
                    .with_context(|| format!("NetherNet TCP {addr}"))?;
                let listener = socket.listen(256)?;
                eprintln!("NetherNet signaling TCP {}", listener.local_addr()?);
                tokio::spawn(http::listen(listener, hub.clone(), http.clone()));
            }
            // Respect a loopback-only server. Never expose its LAN endpoint off-host.
            let bind = if s.ip.is_loopback() {
                s.ip
            } else {
                std::net::Ipv4Addr::UNSPECIFIED
            };
            let socket = UdpSocket::bind((bind, 7551))
                .await
                .context("NetherNet LAN UDP 7551")?;
            socket.set_broadcast(true)?;
            tokio::spawn(lan::listen(socket, hub.clone()));
            eprintln!("NetherNet LAN UDP {bind}:7551");
            Ok(Some(hub))
        })?;
        Ok(Self { hub, runtime, game })
    }
    pub fn listen_udp(
        &self,
        socket: std::net::UdpSocket,
        id: u64,
        cache: crate::Cache,
        secret: [u8; 16],
        mtu: Option<u16>,
        running: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<()> {
        socket.set_nonblocking(true)?;
        let _guard = self.runtime.enter();
        let socket = UdpSocket::from_std(socket)?;
        let game = self.game.clone();
        self.runtime.spawn(async move {
            if let Err(error) = crate::raknet::listen(socket, game, id, cache, secret, mtu).await {
                eprintln!("UDP receive failed: {error:#}");
                running.store(false, std::sync::atomic::Ordering::Relaxed);
            }
        });
        Ok(())
    }
    pub fn targeted(&self, cmd: &str, args: &str) -> String {
        self.game.targeted(None, cmd, args)
    }
    pub fn stop_requested(&self) -> bool {
        self.game
            .stop_requested
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn names(&self) -> Vec<String> {
        self.game.names()
    }
    pub fn tick_entities(&self) {
        self.game.tick_entities()
    }
    pub fn refresh_settings(&self, settings: &mut Settings) {
        self.game.refresh_settings(settings);
    }
    pub fn update(&self, q: &QueryInfo, settings: &Settings, plugins: &[String]) {
        self.game.set_plugins(plugins);
        self.game.metrics.rotate();
        let Some(hub) = &self.hub else { return };
        let mut info = hub.info.write().unwrap();
        info.set_mode(settings.mode);
        info.players = q.players as i32;
        info.max_players = q.max_players as i32;
    }
    pub fn autosave(&self) {
        if !self
            .game
            .autosave
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let game = self.game.clone();
        self.runtime.spawn_blocking(move || {
            if let Err(error) = game.save() {
                eprintln!("World autosave failed: {error:#}")
            }
        });
    }
    pub fn shutdown(self) -> Result<()> {
        if let Some(hub) = self.hub {
            hub.stop.send_replace(true);
            self.runtime.block_on(async {
                let _ =
                    tokio::time::timeout(Duration::from_secs(2), hub.capacity.acquire_many(256))
                        .await;
                if let Some(mux) = &hub.mux {
                    let _ = mux.close().await;
                }
            });
        }
        self.runtime.shutdown_timeout(Duration::from_secs(1));
        self.game.save()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
