//! Supported subset of Config::parseProperties and ServerConfigGroup.
use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    pub fn parse(input: &str) -> Option<Self> {
        match input.to_ascii_lowercase().as_str() {
            "0" | "s" | "survival" => Some(Self::Survival),
            "1" | "c" | "creative" => Some(Self::Creative),
            "2" | "a" | "adventure" => Some(Self::Adventure),
            "3" | "v" | "view" | "spectator" => Some(Self::Spectator),
            _ => None,
        }
    }
    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Survival),
            1 => Some(Self::Creative),
            2 => Some(Self::Adventure),
            3 => Some(Self::Spectator),
            _ => None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Settings {
    pub properties: std::path::PathBuf,
    pub motd: String,
    pub max_players: i64,
    pub mode: GameMode,
    pub force_mode: bool,
    pub ip: Ipv4Addr,
    pub ip6: Ipv6Addr,
    pub port: u16,
    pub port6: u16,
    pub ipv6: bool,
    pub online: bool,
    pub hardcore: bool,
    pub pvp: bool,
    pub spawn_animals: bool,
    pub mob_griefing: bool,
    pub difficulty: u8,
    pub query: bool,
    pub whitelist: bool,
    pub world: String,
    pub bds_dir: Option<std::path::PathBuf>,
    pub bds_source: Option<std::path::PathBuf>,
    pub seed: Option<i64>,
    pub view_distance: i32,
}

pub fn difficulty(value: &str) -> Option<u8> {
    match value.trim().to_ascii_lowercase().as_str() {
        "0" | "peaceful" | "p" => Some(0),
        "1" | "easy" | "e" => Some(1),
        "2" | "normal" | "n" => Some(2),
        "3" | "hard" | "h" => Some(3),
        _ => None,
    }
}

// Generator::convertSeed and Utils::javaStringHash use signed UTF-8 bytes.
fn seed(value: &str) -> Option<i64> {
    if value.is_empty() {
        return None;
    }
    let digits = value.strip_prefix('-').unwrap_or(value);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return Some(value.parse().unwrap_or(if value.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }));
    }
    let hash = value.bytes().fold(0u32, |h, b| {
        h.wrapping_mul(31).wrapping_add_signed(i32::from(b as i8))
    });
    Some(i64::from(hash))
}
impl Settings {
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut props = HashMap::new();
        for line in input.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let value = v.trim();
                let value = match value.to_ascii_lowercase().as_str() {
                    "yes" | "true" | "on" => "1",
                    "no" | "false" | "off" => "",
                    _ => value,
                };
                props.insert(k.trim(), value);
            }
        }
        let get = |key, default| props.get(key).copied().unwrap_or(default);
        let flag = |key, default| {
            props
                .get(key)
                .map_or(default, |v| v.parse::<i64>().unwrap_or(0) != 0)
        };
        let address = |key, default| match get(key, "") {
            "" => default,
            v => v,
        };
        let port = |key, default| {
            get(key, default)
                .parse::<u16>()
                .map_err(|_| format!("invalid port in {key}"))
        };
        let hardcore = flag("hardcore", false);
        Ok(Self {
            properties: "server.properties".into(),
            motd: get("motd", "Axolotl-PM Server").into(),
            max_players: get("max-players", "20")
                .parse()
                .map_err(|_| "invalid max-players")?,
            mode: GameMode::parse(get("gamemode", "survival")).unwrap_or(GameMode::Survival),
            force_mode: flag("force-gamemode", false),
            ip: address("server-ip", "0.0.0.0")
                .parse()
                .map_err(|_| "invalid server-ip")?,
            ip6: address("server-ipv6", "::")
                .parse()
                .map_err(|_| "invalid server-ipv6")?,
            port: port("server-port", "19132")?,
            port6: port("server-portv6", "19133")?,
            ipv6: flag("enable-ipv6", true),
            online: flag("xbox-auth", true),
            hardcore,
            pvp: flag("pvp", true),
            spawn_animals: flag("spawn-animals", true),
            mob_griefing: flag("mob-griefing", true),
            difficulty: if hardcore {
                3
            } else {
                difficulty(get("difficulty", "2")).unwrap_or(2)
            },
            query: flag("enable-query", true),
            whitelist: flag("white-list", false),
            view_distance: get("view-distance", "16")
                .parse::<i32>()
                .map_err(|_| "invalid view-distance")?
                .clamp(2, 32),
            bds_dir: props
                .get("bds-dir")
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from),
            bds_source: match get("level-type", "flat").to_ascii_lowercase().as_str() {
                "bds" => {
                    let world = get("level-name", "world");
                    if !matches!(
                        std::path::Path::new(world).components().next(),
                        Some(std::path::Component::Normal(_))
                    ) || world.contains(['/', '\\'])
                        || world == ".bds"
                    {
                        return Err("invalid BDS level-name".into());
                    }
                    Some(match get("bds-source", "") {
                        "" => std::path::Path::new("worlds/.bds").join(world),
                        path => path.into(),
                    })
                }
                "flat" | "default" | "" => None,
                _ => return Err("expected level-type=flat or bds".into()),
            },
            seed: seed(get("level-seed", "")),
            world: get("level-name", "world").into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bds_derives_source_from_level_name() {
        assert!(Settings::parse("").unwrap().bds_source.is_none());
        assert!(Settings::parse("level-type=bds\nlevel-name=../other").is_err());
        let auto = Settings::parse("level-type=bds\nlevel-name=test").unwrap();
        assert_eq!(
            auto.bds_source.unwrap(),
            std::path::Path::new("worlds/.bds/test")
        );
        assert!(auto.bds_dir.is_none());
        let s = Settings::parse("level-type=BDS\nbds-source=worlds/base\nlevel-seed=-7").unwrap();
        assert_eq!(s.bds_source.unwrap(), std::path::Path::new("worlds/base"));
        assert_eq!(s.seed, Some(-7));
    }
    #[test]
    fn config_aliases_and_overrides() {
        let s = Settings::parse("# motd=skip\r\nmotd=a\n motd = x=y \r\nxbox-auth=OfF\ngamemode=V\nserver-ip=\nwhite-list=YES").unwrap();
        assert_eq!(s.motd, "x=y");
        assert_eq!(s.mode, GameMode::Spectator);
        assert!(!s.online && s.whitelist && s.query && s.ipv6);
        assert_eq!(s.ip, Ipv4Addr::UNSPECIFIED);
        assert!(Settings::parse("server-port=65536").is_err());
    }
}
