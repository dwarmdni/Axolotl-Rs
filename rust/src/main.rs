mod bedrock;
mod config;
mod nethernet;
mod network;
mod plugins;
mod raknet;
mod scheduler;

use config::Settings;
use network::Responses;
use plugins::Plugins;
use scheduler::Scheduler;
use socket2::{Domain, Socket, Type};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    net::{SocketAddr, UdpSocket},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Cache = Arc<RwLock<Responses>>;
const TICK: Duration = Duration::from_millis(50);

struct Server {
    settings: Settings,
    service: nethernet::Service,
    plugins: Plugins,
    id: u64,
    cache: Cache,
}

impl Server {
    fn names(&self) -> Vec<String> {
        self.service.names()
    }
    fn regenerate(&mut self) {
        self.service.refresh_settings(&mut self.settings);
        let players = self.names();
        let (mut query, names) = self.plugins.regenerate(&self.settings, players.len());
        query.names = players;
        self.service.update(&query, &self.settings, &names);
        match Responses::build(&self.settings, &query, &names, self.id) {
            Ok(next) => *self.cache.write().unwrap() = next,
            Err(e) => eprintln!("Keeping previous responses: {e}"),
        }
    }
}

fn bind(address: SocketAddr) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::for_address(address), Type::DGRAM, None)?;
    if address.is_ipv6() {
        socket.set_only_v6(true)?
    }
    socket.bind(&address.into())?;
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    Ok(socket.into())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut config = None;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--config") => {
                config = Some(PathBuf::from(args.next().ok_or("missing properties path")?))
            }
            Some("--plugin") => paths.push(PathBuf::from(
                args.next().ok_or("missing trusted plugin path")?,
            )),
            Some("--help" | "-h") => {
                println!("axolotl-rs [--config server.properties] [--plugin TRUSTED_PATH]...\nBedrock discovery, Query and experimental NetherNet sessions.");
                return Ok(());
            }
            _ => return Err(format!("Unknown argument {arg:?}").into()),
        }
    }
    let data = match &config {
        Some(path) => fs::read_to_string(path)?,
        None => match fs::read_to_string("server.properties") {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            other => other?,
        },
    };
    let mut s = Settings::parse(&data)?;
    if let Some(path) = config {
        s.properties = path;
    }
    let nethernet::Config {
        transport,
        player,
        network,
    } = nethernet::Config::read()?;
    let raknet = transport.enabled("raknet");
    let nn = transport.enabled("nethernet");
    let mtu = network.max_mtu_size.unwrap_or(1492);
    if raknet && !(576..=1492).contains(&mtu) {
        return Err("network.max-mtu-size must be 576..=1492".into());
    }
    if !nn && !raknet {
        return Err("No supported transport in pocketmine.yml".into());
    }
    let mut sockets = Vec::new();
    if raknet || s.query {
        let ipv4 = bind((s.ip, s.port).into())?;
        s.port = ipv4.local_addr()?.port();
        sockets.push(ipv4);
        if s.ipv6 {
            let ipv6 = bind((s.ip6, s.port6).into())?;
            s.port6 = ipv6.local_addr()?.port();
            sockets.push(ipv6);
        }
    }
    let id = getrandom::u64().map_err(|e| e.to_string())? >> 1;
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
    let mut plugins = Plugins::default();
    for path in paths {
        plugins
            .load(&path, &s)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let (q, names) = plugins.regenerate(&s, 0);
    let cache = Arc::new(RwLock::new(Responses::build(&s, &q, &names, id)?));
    let signaling = (nn
        && transport
            .nethernet
            .builtin_signaling
            .enabled
            .unwrap_or(true))
    .then_some(&transport.nethernet);
    if !raknet && signaling.is_none() {
        return Err("No enabled built-in transport".into());
    }
    let running = Arc::new(AtomicBool::new(true));
    let flag = running.clone();
    ctrlc::set_handler(move || flag.store(false, Ordering::Relaxed))?;
    let service = nethernet::Service::start(
        &s,
        &q,
        signaling,
        player,
        &names,
        plugins.listeners(),
        running.clone(),
    )?;
    for socket in sockets {
        let addr = socket.local_addr()?;
        service.listen_udp(
            socket,
            id,
            cache.clone(),
            secret,
            raknet.then_some(mtu),
            running.clone(),
        )?;
        let kind = if raknet { "RakNet UDP" } else { "Query UDP" };
        println!("Listening on {addr} ({kind})");
    }
    io::stdout().flush()?;
    let mut server = Server {
        settings: s,
        service,
        plugins,
        id,
        cache,
    };
    let mut tasks = Scheduler::default();
    let query_task = tasks.schedule(20, 20, Server::regenerate);

    let (tx, rx) = mpsc::sync_channel(16);
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut next = Instant::now();
    let mut tick = 0;
    while running.load(Ordering::Relaxed) {
        for line in rx.try_iter().take(16) {
            let line = line.trim().trim_start_matches('/');
            if line.is_empty() {
                continue;
            }
            let (cmd, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let result = server.service.targeted(&cmd.to_ascii_lowercase(), args);
            if !result.is_empty() {
                println!("{result}");
            }
            if server.service.stop_requested() {
                break;
            }
        }
        if server.service.stop_requested() {
            running.store(false, Ordering::Relaxed);
            break;
        }
        tick += 1;
        tasks.heartbeat(tick, &mut server);
        server.service.tick_entities();
        if tick % 6000 == 0 {
            server.service.autosave();
        }
        next = (next + TICK).max(Instant::now());
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    tasks.cancel(query_task);
    tasks.shutdown();
    server.service.shutdown()?;
    Ok(())
}
