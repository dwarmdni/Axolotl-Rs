//! TeleportCommand and server-initiated MovePlayer synchronization.
use super::{
    commands::{argument, by_prefix},
    world::EYE_HEIGHT,
    Game, Pose, Slot,
};

const USAGE: &str = "Usage: /tp [player] <destination|x y z [yaw pitch]>";
const LIMIT: f32 = 30_000_000.0;

fn number(s: &str) -> Result<f32, &'static str> {
    s.parse()
        .ok()
        .filter(|v: &f32| v.is_finite())
        .ok_or("Invalid coordinate")
}

pub(super) fn coordinate(text: &str, origin: f32, min: f32, max: f32) -> Result<f32, &'static str> {
    let value = match text.strip_prefix('~') {
        Some("") => origin,
        Some(delta) => origin + number(delta)?,
        None => number(text)?,
    };
    Ok(value.clamp(min, max))
}

impl Pose {
    fn destination(self, args: &[&str]) -> Result<Self, &'static str> {
        let [x, y, z] = self.position;
        let [pitch, yaw, _] = self.rotation;
        let (yaw, pitch) = if args.len() == 5 {
            (number(args[3])? % 360.0, number(args[4])? % 360.0)
        } else {
            (yaw, pitch)
        };
        Ok(Self {
            position: [
                coordinate(args[0], x, -LIMIT, LIMIT)?,
                coordinate(args[1], y - EYE_HEIGHT, -64.0, 320.0)? + EYE_HEIGHT,
                coordinate(args[2], z, -LIMIT, LIMIT)?,
            ],
            rotation: [pitch, yaw, yaw],
        })
    }
    pub(super) fn acknowledges(self, target: Pose) -> bool {
        self.position
            .into_iter()
            .zip(target.position)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            <= 1.0
    }
}

impl Slot {
    pub(super) fn teleport(&mut self, pose: Pose) {
        self.pose = pose;
        self.movement.teleported();
        self.fall_distance = 0.;
        self.teleport_id = self.teleport_id.wrapping_add(1);
        self.cancel_mining();
    }
}

impl Game {
    pub(super) fn teleport(
        &self,
        sender: Option<&str>,
        mut line: &str,
    ) -> Result<String, &'static str> {
        let mut args = Vec::with_capacity(6);
        while !line.is_empty() {
            if args.len() == 6 {
                return Err(USAGE);
            }
            let (arg, tail) = argument(line).ok_or(USAGE)?;
            args.push(arg);
            line = tail;
        }
        if args.is_empty() {
            return Err(USAGE);
        }
        let subject = if args.len().is_multiple_of(2) {
            args.remove(0)
        } else {
            "@s"
        };
        let subject = if subject == "@s" {
            sender.ok_or(USAGE)?
        } else {
            subject
        };
        let mut players = self.players.lock().unwrap();
        let find = |prefix: &str| by_prefix(players.values(), prefix).ok_or("Player not found");
        let from = find(subject)?;
        let uuid = from.player.uuid;
        let (pose, destination) = if args.len() == 1 {
            let to = find(args[0])?;
            (to.pose, to.player.name.clone())
        } else {
            let pose = from.pose.destination(&args)?;
            let [x, y, z] = pose.position;
            (pose, format!("{x:.2}, {:.2}, {z:.2}", y - EYE_HEIGHT))
        };
        if !self.terrain.contains(pose.block()) {
            return Err("Outside generated world");
        }
        let slot = players.get_mut(&uuid).unwrap();
        slot.teleport(pose);
        Ok(format!("Teleported {} to {destination}", slot.player.name))
    }
}

impl Game {
    pub(super) fn spawn_command(
        &self,
        sender: Option<&str>,
        cmd: &str,
        args: &str,
    ) -> Result<String, &'static str> {
        let personal = cmd == "spawnpoint";
        let usage = if personal {
            "Usage: /spawnpoint [player] [x y z]"
        } else {
            "Usage: /setworldspawn [x y z]"
        };
        let mut players = self.players.lock().unwrap();
        let find = |prefix: &str| by_prefix(players.values(), prefix).ok_or("Player not found");
        let origin = sender.map(find).transpose()?.map(|slot| slot.pose);
        let (target, rest) = if personal {
            let (name, rest) = if args.is_empty() {
                ("@s", "")
            } else {
                argument(args).ok_or(usage)?
            };
            let name = if name == "@s" {
                sender.ok_or(usage)?
            } else {
                name
            };
            (Some(find(name)?.player.uuid), rest)
        } else {
            (None, args)
        };
        let pos = if rest.is_empty() {
            origin.ok_or(usage)?.block()
        } else {
            let coords = rest.split_whitespace().collect::<Vec<_>>();
            if coords.len() != 3 {
                return Err(usage);
            }
            let [x, y, z] = if let Some(pose) = origin {
                let [x, y, z] = pose.position;
                [x, y - EYE_HEIGHT, z]
            } else if personal {
                self.terrain
                    .environment
                    .lock()
                    .unwrap()
                    .spawn
                    .map(|n| n as f32)
            } else {
                [0.0; 3]
            };
            [
                coordinate(coords[0], x, -LIMIT, LIMIT)?,
                coordinate(coords[1], y, -64.0, 320.0)?,
                coordinate(coords[2], z, -LIMIT, LIMIT)?,
            ]
            .map(|v| v.floor() as i32)
        };
        if !super::world::valid_spawn(pos) || !self.terrain.contains(pos) {
            return Err("Spawn outside world");
        }
        let [x, y, z] = pos;
        if let Some(uuid) = target {
            let slot = players.get_mut(&uuid).unwrap();
            slot.spawn = Some(pos);
            Ok(format!(
                "Set spawn for {} to {x}, {y}, {z}",
                slot.player.name
            ))
        } else {
            self.terrain.environment.lock().unwrap().spawn = pos;
            Ok(format!("Set world spawn to {x}, {y}, {z}"))
        }
    }
}
