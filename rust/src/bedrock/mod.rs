//! Common Bedrock session state. No transport-specific headers or socket I/O.
mod access;
mod auth;
mod catalog;
pub mod chat;
mod combat;
mod commands;
pub mod connection;
mod effects;
mod emote;
mod encryption;
mod events;
mod food;
mod forms;
mod vitals;
use effects::Effects;
use vitals::{Damage, Vitals};
mod environment;
mod experience;

use commands::Inbox;
#[cfg(test)]
pub(crate) use encryption::Encryption as TestCipher;
use environment::Environment;
use experience::Experience;
mod death;
mod diagnostics;
mod drops;
mod interaction;
mod inventory;
pub mod metrics;
mod mining;
mod mobs;
mod movement;
mod skin;
mod teleport;
mod terrain;
pub(crate) use terrain::bds::{prepare_bds, Generator};
use terrain::{Pos, Terrain};
mod packs;
use inventory::Inventory;
#[cfg(test)]
pub use packs::fixture;
mod particles;
mod peers;
mod player;
mod profiles;
mod world_event;
use peers::{Peers, Pose};
pub use profiles::Options as PlayerOptions;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};
use tokio::sync::broadcast;
pub mod wire;
pub mod world;

use crate::config::{GameMode, Settings};
use anyhow::{bail, ensure, Context, Result};
use auth::{Auth, Player};
use std::{
    collections::HashMap,
    fs,
    net::IpAddr,
    sync::{Mutex, RwLock},
};
use uuid::Uuid;
use wire::Packet;

fn atomic_write(path: &std::path::Path, bytes: &[u8], replace: bool) -> Result<()> {
    use std::{fs::File, io::Write};
    let temp = path.with_file_name(format!(
        ".axolotl.{}.tmp",
        getrandom::u64().map_err(|e| anyhow::anyhow!("{e}"))?
    ));
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        if replace {
            let old = fs::symlink_metadata(path)?;
            ensure!(old.is_file(), "refusing to replace a non-regular file");
            file.set_permissions(old.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        if replace {
            fs::rename(&temp, path)?;
        } else {
            fs::hard_link(&temp, path)?;
            fs::remove_file(&temp)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[derive(Clone)]
struct Slot {
    ip: IpAddr,
    player: Arc<Player>,
    pose: Pose,
    spawn: Option<Pos>,
    last_death: Option<Pos>,
    teleport_id: u64,
    mining: Option<mining::Mining>,
    pending_break: Option<mining::PendingBreak>,
    mode: GameMode,
    xp: Experience,
    vitals: Vitals,
    damage: Damage,
    effects: Effects,
    xp_cooldown: u8,
    chorus_cooldown: u8,
    fall_distance: f32,
    movement: movement::Movement,
    swings: u64,
    emote: emote::Emote,
    skin_revision: u64,
    eating: Option<food::Eating>,
    inventory: Arc<Inventory>,
    inventory_dirty: bool,
    inbox: Arc<Mutex<Inbox>>,
    profile: Option<Arc<profiles::Profile>>,
    actor: u32,
    active: bool,
    dead: bool,
}
pub struct Game {
    auth: Auth,
    plugin_names: RwLock<Vec<String>>,
    pub(crate) listeners: Vec<crate::plugins::Listener>,
    pub stop_requested: AtomicBool,
    pub autosave: AtomicBool,
    timings: diagnostics::Timings,
    pub metrics: metrics::Metrics,
    settings: Settings,
    terrain: Terrain,
    open_lids: Mutex<HashMap<Pos, inventory::containers::Container>>,
    drops: drops::Drops,
    animals: mobs::Animals,
    profiles: Option<profiles::Store>,
    packs: packs::Packs,
    players: Mutex<HashMap<Uuid, Slot>>,
    next_actor: AtomicU32,
    world_events: broadcast::Sender<world_event::WorldEvent>,
    messages: broadcast::Sender<Packet>,
    access: RwLock<access::Access>,
}
impl Game {
    pub fn open_profiles(&mut self, dir: &std::path::Path, opts: PlayerOptions) -> Result<()> {
        self.profiles = profiles::Store::open(dir, opts)?;
        Ok(())
    }
    pub fn open_world(&mut self, generator: Option<Generator>) -> Result<()> {
        if self.settings.bds_source.is_none() {
            self.terrain.environment.get_mut().unwrap().seed = match self.settings.seed {
                Some(seed) => seed,
                None => i64::from(getrandom::u32().map_err(|e| anyhow::anyhow!("{e}"))? as i32),
            };
        }
        self.terrain
            .attach(std::path::Path::new("worlds"), &self.settings.world)?;
        if let Some(generator) = generator {
            self.terrain.start_bds(generator);
        }
        self.animals.attach(
            &std::path::Path::new("worlds").join(&self.settings.world),
            &self.next_actor,
        )?;
        if self.settings.hardcore {
            self.terrain.environment.get_mut().unwrap().difficulty = 3;
        }
        Ok(())
    }
    pub fn save(&self) -> Result<usize> {
        let _span = self.timings.measure("save");
        let chunks = self.terrain.save();
        self.animals.save()?;
        if let Some(store) = &self.profiles {
            store.save(self)?;
        }
        chunks
    }
    #[cfg(test)]
    pub fn load_test_packs(&mut self, dir: &std::path::Path) -> Result<()> {
        self.packs = packs::Packs::load(dir)?;
        Ok(())
    }
    pub fn new(settings: &Settings) -> Result<Self> {
        let mut terrain = Terrain::default();
        terrain.environment.get_mut().unwrap().difficulty = settings.difficulty;
        if let Some(path) = &settings.bds_source {
            terrain.load_bds(path, settings.seed)?;
        }
        Ok(Self {
            auth: Auth::default(),
            plugin_names: Default::default(),
            listeners: Vec::new(),
            stop_requested: AtomicBool::new(false),
            autosave: AtomicBool::new(true),
            timings: Default::default(),
            metrics: Default::default(),
            settings: settings.clone(),
            terrain,
            drops: Default::default(),
            animals: Default::default(),
            profiles: None,
            open_lids: Default::default(),
            packs: packs::Packs::load(std::path::Path::new("resource_packs"))?,
            players: Mutex::default(),
            next_actor: AtomicU32::new(1),
            access: RwLock::new(access::Access::open(std::path::Path::new("."), settings)?),
            world_events: broadcast::channel(1024).0,
            messages: broadcast::channel(128).0,
        })
    }
    pub fn set_plugins(&self, plugins: &[String]) {
        let mut names = plugins.to_vec();
        names.sort_unstable();
        *self.plugin_names.write().unwrap() = names;
    }
    pub fn status(&self) -> String {
        format!(
            "{} | World {} | Players {}/{}",
            self.metrics.summary(),
            self.settings.world,
            self.names().len(),
            self.settings.max_players
        )
    }
    pub fn announce(&self, message: String) {
        println!("{message}");
        let _ = self.messages.send(chat::raw(&message));
    }
    pub fn names(&self) -> Vec<String> {
        let players = self.players.lock().unwrap();
        let mut names: Vec<_> = players
            .values()
            .filter(|s| s.active)
            .map(|s| s.player.name.clone())
            .collect();
        names.sort_unstable();
        names
    }
    fn reserve(&self, player: &Arc<Player>, ip: IpAddr, inbox: Arc<Mutex<Inbox>>) -> Result<u32> {
        let name = player.name.to_ascii_lowercase();
        let mut players = self.players.lock().unwrap();
        let acl = self.access.read().unwrap();
        acl.check(&name, ip)?;
        ensure!(
            (players.len() as i64) < self.settings.max_players,
            "server full"
        );
        ensure!(
            !players.contains_key(&player.uuid)
                && !players
                    .values()
                    .any(|v| v.player.name.eq_ignore_ascii_case(&name)),
            "duplicate login"
        );
        let actor = self.next_actor.fetch_add(1, Ordering::Relaxed);
        ensure!(actor <= i32::MAX as u32, "actor range exhausted");
        players.insert(
            player.uuid,
            Slot {
                ip,
                player: player.clone(),
                pose: self
                    .terrain
                    .safe_spawn(self.terrain.environment.lock().unwrap().spawn),
                spawn: None,
                last_death: None,
                teleport_id: 0,
                mining: None,
                pending_break: None,
                mode: acl.mode,
                xp: Experience::default(),
                vitals: Default::default(),
                damage: Default::default(),
                effects: Default::default(),
                xp_cooldown: 0,
                chorus_cooldown: 0,
                fall_distance: 0.,
                movement: Default::default(),
                swings: 0,
                emote: Default::default(),
                skin_revision: 0,
                eating: None,
                inventory: Arc::default(),
                inventory_dirty: false,
                inbox,
                profile: None,
                actor,
                active: false,
                dead: false,
            },
        );
        Ok(actor)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Login,
    Handshake,
    Packs,
    Stack,
    Ready,
    Playing,
}
pub struct Session<'a> {
    game: &'a Game,
    ip: IpAddr,
    transport: auth::LoginTransport,
    waiting: Option<Player>,
    next_cipher: Option<encryption::Encryption>,
    player: Option<Arc<Player>>,
    peers: Peers,
    items: drops::Visible,
    animals: mobs::Visible,
    animal_prompt: mobs::Prompt,
    cracks: mining::Cracks,
    inbox: Arc<Mutex<Inbox>>,
    world_events: Option<broadcast::Receiver<world_event::WorldEvent>>,
    updates: broadcast::Receiver<terrain::BlockChange>,
    edits: usize,
    download: packs::Download,
    phase: Phase,
    login_packet: Option<u32>,
    environment: Environment,
    sent_mode: GameMode,
    sent_xp: Experience,
    sent_vitals: Vitals,
    sent_effects: Effects,
    sent_hits: u64,
    sent_totems: u64,
    sent_flags: player::Flags,
    sent_operator: bool,
    sent_flight: bool,
    last_skin_id: Option<String>,
    sent_spawn: Option<Pos>,
    sent_teleport: u64,
    awaiting_move: bool,
    death_screen: bool,
    actor: u32,
    view: world::View,
    chat_budget: usize,
    forms: forms::Forms,
    messages: Option<broadcast::Receiver<Packet>>,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        if let Some(player) = &self.player {
            if self.playing() {
                self.game.detach_animals(player.uuid);
                self.forms.dispatch(
                    self.game,
                    player,
                    self.actor,
                    axolotl_sdk::Event::Quit,
                    &mut Vec::new(),
                );
            }
            if let Some(store) = &self.game.profiles {
                store.logout(self.game, player);
            } else {
                self.game.players.lock().unwrap().remove(&player.uuid);
            }
        }
    }
}
pub fn disconnect(message: &str) -> Packet {
    let mut p = Packet::new(5);
    p.raw(&[0, 0]);
    p.string(message);
    p.string("");
    p
}
pub fn status(code: u32) -> Packet {
    let mut p = Packet::new(2);
    p.raw(&code.to_be_bytes());
    p
}
impl<'a> Session<'a> {
    pub fn new(game: &'a Game, ip: IpAddr, binding: Option<[u8; 32]>) -> Self {
        Self {
            game,
            ip,
            transport: auth::LoginTransport::WebRtc(binding),
            waiting: None,
            next_cipher: None,
            player: None,
            peers: Default::default(),
            items: Default::default(),
            animals: Default::default(),
            animal_prompt: Default::default(),
            cracks: Default::default(),
            inbox: Default::default(),
            world_events: None,
            updates: game.terrain.subscribe(),
            edits: 0,
            download: Default::default(),
            phase: Phase::Login,
            login_packet: None,
            environment: *game.terrain.environment.lock().unwrap(),
            sent_mode: game.settings.mode,
            sent_xp: Experience::default(),
            sent_vitals: Default::default(),
            sent_effects: Default::default(),
            sent_hits: 0,
            sent_totems: 0,
            sent_flags: Default::default(),
            sent_operator: false,
            sent_flight: false,
            last_skin_id: None,
            sent_spawn: None,
            sent_teleport: 0,
            awaiting_move: false,
            death_screen: false,
            actor: 0,
            view: Default::default(),
            chat_budget: 2,
            forms: Default::default(),
            messages: None,
        }
    }
    pub async fn next_pack_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        self.download.next(&self.game.packs).await
    }
    pub fn raknet(game: &'a Game, ip: IpAddr) -> Self {
        let mut session = Self::new(game, ip, None);
        session.transport = auth::LoginTransport::RakNet;
        session
    }
    async fn accept(&mut self, player: Player, output: &mut Vec<Packet>) -> Result<()> {
        // Like Axolotl-PM, retire the previous session only after login
        // verification. Self-signed identities never displace another player.
        if !player.xuid.is_empty() {
            let previous = {
                let players = self.game.players.lock().unwrap();
                players
                    .get(&player.uuid)
                    .filter(|old| {
                        old.player.xuid == player.xuid
                            && old.player.name.eq_ignore_ascii_case(&player.name)
                    })
                    .and_then(|old| old.inbox.lock().unwrap().replace.clone())
            };
            if let Some(previous) = previous {
                self.game
                    .access
                    .read()
                    .unwrap()
                    .check(&player.name.to_ascii_lowercase(), self.ip)?;
                let _ = previous.send(());
                tokio::time::timeout(std::time::Duration::from_secs(2), previous.closed())
                    .await
                    .context("previous session still closing")?;
            }
        }
        let player = Arc::new(player);
        self.actor = self.game.reserve(&player, self.ip, self.inbox.clone())?;
        self.player = Some(player.clone());
        if let Some(store) = &self.game.profiles {
            let (profile, pose, inventory) = store
                .load(&player, &self.game.settings.world)
                .context("player profile rejected")?;
            let mut players = self.game.players.lock().unwrap();
            let slot = players.get_mut(&player.uuid).unwrap();
            if !self.game.settings.force_mode {
                slot.mode = profile.mode.unwrap_or(slot.mode);
                self.sent_mode = slot.mode;
            }
            slot.xp = profile.xp;
            if profile.dead {
                slot.damage.protection = 60;
            } else {
                slot.vitals = profile.vitals;
                slot.effects = profile.effects.clone();
                slot.recalculate_effects();
            }
            slot.spawn = profile.spawn.filter(|pos| self.game.terrain.contains(*pos));
            slot.last_death = profile.death_in(&self.game.settings.world);
            // Player::doFirstSpawn forces respawn after logout on the death screen.
            let pose = if profile.dead {
                Some(self.game.respawn_pose(slot))
            } else {
                pose
            };
            slot.profile = Some(Arc::new(profile));
            if let Some(pose) = pose.filter(|p| self.game.terrain.contains(p.block())) {
                slot.pose = pose;
            }
            slot.inventory = Arc::new(inventory);
        }
        self.phase = Phase::Packs;
        output.extend([status(0), self.game.packs.info()]);

        Ok(())
    }
    pub fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Playing)
    }
    pub fn playing(&self) -> bool {
        self.phase == Phase::Playing
    }
    fn mode(&self) -> GameMode {
        self.game.players.lock().unwrap()[&self.player.as_ref().unwrap().uuid].mode
    }
    fn pose(&self) -> Pose {
        self.game.players.lock().unwrap()[&self.player.as_ref().unwrap().uuid].pose
    }
    fn edit_inventory<T>(&self, f: impl FnOnce(&mut Inventory, GameMode) -> T) -> T {
        let mut players = self.game.players.lock().unwrap();
        let slot = players
            .get_mut(&self.player.as_ref().unwrap().uuid)
            .unwrap();
        let old = slot.inventory.hand();
        let value = f(Arc::make_mut(&mut slot.inventory), slot.mode);
        if old != slot.inventory.hand() {
            slot.eating = None;
        }
        value
    }
    pub fn start_game(&mut self) -> Packet {
        self.environment = *self.game.terrain.environment.lock().unwrap();
        let mut settings = self.game.settings.clone();
        self.game.refresh_settings(&mut settings);
        world::start_game(
            &settings,
            self.actor,
            self.pose(),
            self.mode(),
            self.environment,
        )
    }
    fn operator(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| self.game.is_op(&p.name))
    }
    pub fn initial(&mut self) -> Vec<Packet> {
        self.sent_operator = self.operator();
        let player = self.player.as_ref().unwrap();
        let (inventory, effects, last_death) = {
            let players = self.game.players.lock().unwrap();
            let slot = &players[&player.uuid];
            self.sent_mode = slot.mode;
            self.sent_xp = slot.xp;
            self.sent_vitals = slot.vitals;
            self.sent_flags = slot.flags();
            self.sent_flight = slot.movement.creative_flight;
            (
                slot.inventory.clone(),
                slot.effects.clone(),
                slot.last_death,
            )
        };
        let mut packets = Vec::from(player::initial(
            self.actor,
            &self.sent_mode,
            self.sent_operator,
            self.sent_flight,
            self.sent_xp,
            self.sent_vitals,
        ));
        packets.insert(1, catalog::available(self.sent_operator));
        self.sent_effects.sync(&effects, self.actor, &mut packets);
        packets.push(player::metadata(
            self.actor,
            true,
            self.sent_flags,
            last_death,
        ));
        inventory.initial(self.actor, &mut packets);
        self.peers.list_self(self.actor, player, &mut packets);
        packets
    }
    pub fn take_final(&self) -> Option<Packet> {
        self.inbox.lock().unwrap().take_final()
    }
    // Successful local edits drain the same queue as the tick, so the
    // acting client gets an immediate reply without a duplicate next tick.
    fn flush_changes(&mut self, output: &mut Vec<Packet>) {
        for _ in 0..256 {
            match self.updates.try_recv() {
                Ok(change) if self.view.contains(change.pos) => change.append(output),
                Ok(_) => {}
                Err(broadcast::error::TryRecvError::Lagged(_)) => {
                    self.view.refresh();
                    self.updates = self.game.terrain.subscribe();
                    break;
                }
                Err(_) => break,
            }
        }
    }
    pub fn tick(&mut self) -> Vec<Packet> {
        let _span = self.game.timings.measure("session_tick");
        self.chat_budget = 2;
        self.edits = 0;
        let terrain = &self.game.terrain;
        let mut output = Vec::new();
        self.environment
            .sync(*terrain.environment.lock().unwrap(), &mut output);
        self.flush_changes(&mut output);
        if self.playing() {
            {
                let mut inbox = self.inbox.lock().unwrap();
                inbox.drain(&mut output);
                for _ in 0..16 {
                    let Some((owner, action)) = inbox.feedback.pop_front() else {
                        break;
                    };
                    self.forms.feedback(owner, action, &mut output);
                }
            }
            let slots: Vec<_> = {
                let mut players = self.game.players.lock().unwrap();
                if let Some(me) = players.get_mut(&self.player.as_ref().unwrap().uuid) {
                    me.sync_container(terrain, &mut output);
                }
                let slots = players.values().filter(|s| s.active).cloned().collect();
                let me = players
                    .get_mut(&self.player.as_ref().unwrap().uuid)
                    .unwrap();
                me.inventory_dirty = false;
                if let Some(mining::PendingBreak::Correct(pos)) = me.pending_break {
                    me.pending_break = None;
                    if self.view.contains(pos) {
                        output.push(terrain.update(pos));
                    }
                }
                slots
            };
            if let Some(slot) = slots.iter().find(|s| s.actor == self.actor) {
                if slot.movement.vehicle.is_some() {
                    self.view.movement(slot.pose.block(), &mut output);
                }
                self.animal_prompt.sync(self.game, slot, &mut output);
                let flags = slot.flags();
                let life_changed = self.death_screen != slot.dead;
                if self.sent_flags != flags || life_changed {
                    self.sent_flags = flags;
                    let death = if life_changed { slot.last_death } else { None };
                    output.push(player::metadata(self.actor, false, flags, death));
                }
                self.sent_effects
                    .sync(&slot.effects, self.actor, &mut output);
                if !slot.dead && self.sent_hits != slot.damage.hits {
                    output.push(player::hurt(self.actor));
                }
                self.sent_hits = slot.damage.hits;
                if self.sent_totems != slot.damage.totems {
                    player::totem(self.actor, slot.pose, &mut output);
                    self.sent_totems = slot.damage.totems;
                }
                if slot.dead == self.death_screen
                    && (slot.xp != self.sent_xp || slot.vitals.changed(self.sent_vitals))
                {
                    output.push(player::attributes(self.actor, slot.vitals, slot.xp));
                }
                self.sent_vitals = slot.vitals;
                self.sent_xp = slot.xp;
                self.sync_death(slot, &mut output);
                if self.sent_spawn != slot.spawn {
                    self.sent_spawn = slot.spawn;
                    if let Some(pos) = slot.spawn {
                        output.push(world::spawn_update(pos, true));
                    }
                }
                if self.sent_teleport != slot.teleport_id {
                    self.sent_teleport = slot.teleport_id;
                    self.awaiting_move = true;
                    self.view.movement(slot.pose.block(), &mut output);
                    output.push(slot.pose.movement(self.actor, true, None));
                }
                if slot.inventory_dirty {
                    slot.inventory.sync(self.actor, &mut output);
                }
                let op = self.operator();
                let flight = slot.movement.creative_flight;
                if slot.mode == self.sent_mode
                    && (op != self.sent_operator || flight != self.sent_flight)
                {
                    output.push(player::abilities(self.actor, &slot.mode, op, flight));
                }
                self.sent_flight = flight;
                if op != self.sent_operator {
                    self.sent_operator = op;
                    output.push(catalog::available(op));
                    output.push(chat::raw(if op {
                        "You are now an operator"
                    } else {
                        "You are no longer an operator"
                    }));
                }
                if slot.mode != self.sent_mode {
                    self.sent_mode = slot.mode;
                    output.extend(player::mode_change(self.actor, &slot.mode, op, flight));
                    output.push(Inventory::creative_catalog());
                    output.push(chat::raw(&format!(
                        "Your game mode has been updated to {:?}",
                        slot.mode
                    )));
                }
            }
            output.extend(self.view.tick(terrain));
            self.cracks.update(&slots, &self.view, &mut output);
            self.items.update(&self.game.drops, &self.view, &mut output);
            self.peers.update(
                &slots,
                self.actor,
                &self.view,
                &self.game.access.read().unwrap().operators,
                &mut output,
            );
            self.animals
                .update(&self.game.animals, &self.view, &mut output);
        } else {
            output.extend(self.view.tick(terrain));
        }
        if let Some(rx) = &mut self.world_events {
            world_event::receive(rx, &self.view, &mut output);
        }
        if let Some(rx) = &mut self.messages {
            for _ in 0..16 {
                match rx.try_recv() {
                    Ok(message) => output.push(message),
                    Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
        output
    }
    pub async fn receive(&mut self, frame: &[u8]) -> Result<Vec<Packet>> {
        let _span = self.game.timings.measure("receive");
        let batch = wire::decode(frame)?;
        let mut output = Vec::new();
        let packets = wire::split(&batch)?;
        let packets_len = packets.len();
        for (id, mut r) in packets {
            if !self.ready() {
                self.login_packet = Some(id);
            }
            if self.playing()
                && !matches!(id, 0x73 | 0x138 | 0x81)
                && (self.death_screen
                    || self.game.players.lock().unwrap()[&self.player.as_ref().unwrap().uuid].dead)
            {
                self.death_input(id, &mut r, &mut output)?;
                continue;
            }
            match id {
                1 if self.phase == Phase::Login => {
                    let (player, key) = self
                        .game
                        .auth
                        .login(r, self.game.settings.online, self.transport)
                        .await?;
                    if matches!(self.transport, auth::LoginTransport::RakNet) {
                        ensure!(packets_len == 1, "login must be its own batch");
                        let (challenge, cipher) = encryption::Encryption::handshake(&key)?;
                        self.waiting = Some(player);
                        self.next_cipher = Some(cipher);
                        self.phase = Phase::Handshake;
                        output.push(challenge);
                    } else {
                        self.accept(player, &mut output).await?;
                    }
                    continue;
                }
                4 if self.phase == Phase::Handshake => {
                    ensure!(
                        self.next_cipher.is_none() && packets_len == 1,
                        "invalid handshake"
                    );
                    r.end()?;
                    let player = self.waiting.take().unwrap();
                    self.accept(player, &mut output).await?;
                    continue;
                }
                0x54 if self.phase == Phase::Packs => {
                    self.download.enqueue(&self.game.packs, &mut r)?;
                }
                8 => {
                    let ordinal = r.uint()?;
                    let label = r.string()?;
                    match (ordinal, label) {
                        (1, "downloading") if self.phase == Phase::Packs => {
                            self.download
                                .request(&self.game.packs, &mut r, &mut output)?
                        }
                        (2, "downloadingfinished") if self.phase == Phase::Packs => {
                            ensure!(
                                !self.download.pending(),
                                "premature resource pack completion"
                            );
                            self.phase = Phase::Stack;
                            output.push(self.game.packs.stack());
                        }
                        (3, "resourcepackstackfinished") if self.phase == Phase::Stack => {
                            self.phase = Phase::Ready
                        }
                        _ => bail!("unexpected pack response"),
                    }
                }
                0x45 if self.ready() => self.view.request(
                    &mut r,
                    &self.game.settings,
                    self.pose().block(),
                    &mut output,
                )?,
                0x71 if self.phase == Phase::Ready => {
                    ensure!(
                        self.view.spawned() && r.uint()? == self.actor,
                        "invalid spawn acknowledgement"
                    );
                    r.end()?;
                    let player = self.player.as_ref().unwrap();
                    self.game
                        .players
                        .lock()
                        .unwrap()
                        .get_mut(&player.uuid)
                        .unwrap()
                        .active = true;
                    self.world_events = Some(self.game.world_events.subscribe());
                    self.messages = Some(self.game.messages.subscribe());
                    self.phase = Phase::Playing;
                    output.push(player::metadata(self.actor, false, self.sent_flags, None));
                    self.forms.dispatch(
                        self.game,
                        player,
                        self.actor,
                        axolotl_sdk::Event::Join,
                        &mut output,
                    );
                }
                0x1f | 0x93 if self.ready() => {
                    if id == 0x1f {
                        self.edit_inventory(|inv, _| inv.select(self.actor, &mut r, &mut output))?;
                    } else {
                        output.push(self.stacks(inventory::Request::read_batch(&mut r)?));
                    }
                }
                9 | 0x4d if self.playing() => {
                    let player = self.player.as_ref().unwrap();
                    self.game.chat(
                        &player.name,
                        id,
                        &mut r,
                        &mut self.chat_budget,
                        &mut output,
                        |line, out| {
                            self.forms.dispatch(
                                self.game,
                                player,
                                self.actor,
                                axolotl_sdk::Event::Chat {
                                    message: line,
                                    cancelled: false,
                                },
                                out,
                            )
                        },
                    )?;
                }
                0x65 if self.playing() => {
                    self.forms.response(
                        self.game,
                        self.player.as_ref().unwrap(),
                        self.actor,
                        &mut r,
                        &mut output,
                    )?;
                }
                0x3e if self.playing() => {
                    let requested = r.int()?;
                    let (current, flight) = {
                        let slots = self.game.players.lock().unwrap();
                        let slot = &slots[&self.player.as_ref().unwrap().uuid];
                        (slot.mode, slot.movement.creative_flight)
                    };
                    if requested != world::mode(&current) {
                        output.extend(player::mode_change(
                            self.actor,
                            &current,
                            self.operator(),
                            flight,
                        ));
                    }
                }
                0x5d if self.playing() => self.change_skin(&mut r)?,
                0x8a if self.playing() => self.emote(&mut r)?,
                0x90 if self.playing() => self.input(&mut r, &mut output)?,
                0x21 if self.playing() => {
                    let action = r.byte()?;
                    let target = r.ulong()?;
                    if r.flag()? {
                        for _ in 0..3 {
                            r.float()?;
                        }
                    }
                    r.end()?;
                    if action == 4 {
                        self.animal_prompt.target = u32::try_from(target)
                            .ok()
                            .filter(|&id| self.animals.contains(id))
                            .unwrap_or(0);
                    }
                    if action == 3 {
                        self.leave_pig(target);
                    }
                    // InteractPacket::ACTION_OPEN_INVENTORY targets the local actor.
                    if action == 6 && target == u64::from(self.actor) {
                        self.edit_inventory(|inv, _| inv.open_main(self.actor, &mut output))?;
                    }
                }
                0x2f if self.playing() => {
                    let window = r.byte()?;
                    let kind = r.byte()?;
                    r.flag()?;
                    r.end()?;
                    self.edit_inventory(|inv, _| {
                        inv.acknowledge_close(self.actor, window, kind, &mut output)
                    })?;
                }
                0x22 if self.playing() => self.pick_block(&mut r, &mut output)?,
                0x1e if self.playing() => self.transaction(&mut r, &mut output)?,
                0x24 if self.playing() => self.action(&mut r, &mut output)?,
                0x138 if self.player.is_some() => {
                    r.int()?;
                    match r.byte()? {
                        0 => {}
                        1 => {
                            r.take(4)?;
                        }
                        _ => bail!("invalid loading screen ID"),
                    }
                }
                0x81 if self.player.is_some() => ensure!(r.byte()? <= 1, "invalid cache flag"),
                0x73 if self.player.is_some() => {
                    let stamp = r.take(8)?;
                    match r.byte()? {
                        0 => {}
                        1 => {
                            let mut reply = Packet::new(id);
                            reply.raw(stamp);
                            reply.raw(&[0]);
                            output.push(reply)
                        }
                        _ => bail!("invalid latency flag"),
                    }
                }
                1 | 5 | 0x71 => bail!("unexpected session packet"),
                // Other game packets are ignored until their gameplay handlers are ported.
                _ if self.ready() => continue,
                _ => bail!("unexpected login packet"),
            }
            r.end()?;
        }
        Ok(output)
    }
}
