//! Dota's own Game State Integration: the game posts JSON to this app while it runs.
//! Players don't get an enemy pick list, but the minimap block names enemy heroes once they have been visible.
use serde::Serialize;
use serde_json::Value;
use std::{collections::{HashMap, HashSet}, fs, io::{self, Read}, path::PathBuf, sync::Mutex, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

pub const PORT: u16 = 47424;
const FILE: &str = "gamestate_integration_counter_build.cfg";
const HEARTBEAT: u64 = 10;

fn config() -> String {
    format!("\"Dota Counter Build\"\n{{\n\t\"uri\"\t\t\"http://127.0.0.1:{PORT}/\"\n\t\"timeout\"\t\"5.0\"\n\t\"buffer\"\t\"0.5\"\n\t\"throttle\"\t\"1.0\"\n\t\"heartbeat\"\t\"{HEARTBEAT}.0\"\n\t\"data\"\n\t{{\n\t\t\"provider\"\t\"1\"\n\t\t\"map\"\t\t\"1\"\n\t\t\"player\"\t\"1\"\n\t\t\"hero\"\t\t\"1\"\n\t\t\"minimap\"\t\"1\"\n\t}}\n}}\n")
}

/// Dota's cfg folder, found through Steam's list of library folders.
fn cfg_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("COUNTER_BUILD_DOTA_CFG") { return Some(d.into()) } // for testing
    let steam: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").ok()?.get_value("SteamPath").ok()?;
    let list = fs::read_to_string(PathBuf::from(&steam).join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    std::iter::once(steam).chain(library_paths(&list)).map(|p| PathBuf::from(p).join("steamapps/common/dota 2 beta/game/dota/cfg")).find(|d| d.is_dir())
}
fn library_paths(vdf: &str) -> Vec<String> {
    vdf.lines().filter_map(|l| l.trim().strip_prefix("\"path\"")).map(|v| v.trim().trim_matches('"').replace(r"\\", r"\")).collect()
}

pub fn install() -> Result<(), String> {
    let dir = cfg_dir().ok_or("Couldn't find Dota 2 on this PC.")?.join("gamestate_integration");
    fs::create_dir_all(&dir).and_then(|_| fs::write(dir.join(FILE), config())).map_err(|e| format!("Couldn't write to the Dota folder: {e}"))
}
/// Whether the settings file is in place. A copy written by another version is brought up to date.
pub fn installed() -> bool {
    let Some(file) = cfg_dir().map(|d| d.join("gamestate_integration").join(FILE)) else { return false };
    match fs::read_to_string(&file) { Ok(t) if t == config() => true, Ok(_) => fs::write(&file, config()).is_ok(), Err(_) => false }
}

#[derive(Default)]
pub struct Game { heard: Option<Instant>, live: bool, id: String, key: String, time: i64, hero: String, midway: bool, order: Vec<String>, seen: HashMap<String, (u32, u32)> }

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View { pub installed: bool, pub error: Option<String>, pub connected: bool, #[serde(rename = "match")] pub game: Option<String>, pub midway: bool, pub hero: i64, pub enemies: Vec<i64> }

impl Game {
    pub fn update(&mut self, v: &Value) {
        self.heard = Some(Instant::now());
        // Anything but "playing" on a team is a menu, a replay or spectating.
        let team = match v["player"]["team_name"].as_str() { Some("radiant") => 2, Some("dire") => 3, _ => 0 };
        let id = v["map"]["matchid"].as_str().unwrap_or("");
        self.live = team != 0 && !id.is_empty() && v["player"]["activity"].as_str() == Some("playing");
        if !self.live { return }
        let time = v["map"]["game_time"].as_i64().unwrap_or(self.time);
        // Bot and demo games all have match ID 0, so a clock that jumps back marks a new one.
        if id != self.id || (id == "0" && time < self.time - 30) {
            let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
            *self = Game { heard: self.heard, live: true, id: id.into(), key: if id == "0" { format!("local-{started}") } else { id.into() }, ..Default::default() };
        }
        self.time = time;
        self.midway = v["map"]["customgamename"].as_str().is_some_and(|n| n.contains("dark_carnival"));
        if let Some(h) = v["hero"]["name"].as_str().and_then(|n| n.strip_prefix("npc_dota_hero_")) { self.hero = h.into() }

        // Other icon types also carry hero names, including heroes that aren't in the match.
        let mut now: HashSet<(&str, bool)> = HashSet::new();
        for u in v["minimap"].as_object().into_iter().flat_map(|m| m.values()) {
            let Some(name) = u["unitname"].as_str().and_then(|n| n.strip_prefix("npc_dota_hero_")) else { continue };
            let own = u["team"].as_i64() == Some(team);
            match u["image"].as_str() {
                Some("minimap_enemyicon") if !own && !(u["xpos"].as_f64() == Some(0.0) && u["ypos"].as_f64() == Some(0.0)) => { now.insert((name, true)); }
                Some("minimap_herocircle" | "minimap_herocircle_self") if own => { now.insert((name, false)); }
                _ => {}
            }
        }
        for (name, enemy) in now {
            let n = self.seen.entry(name.into()).or_default();
            if enemy { n.0 += 1 } else { n.1 += 1 }
            if n.0 == 2 && enemy { self.order.push(name.into()) }
        }
    }

    /// Enemies in the order they showed up. Illusions can put a hero on both teams; the side it is seen on more wins.
    fn enemies(&self) -> Vec<&str> { self.order.iter().filter(|n| **n != self.hero && self.seen[*n].0 > self.seen[*n].1).map(|n| n.as_str()).take(5).collect() }

    pub fn view(&self, id: impl Fn(&str) -> Option<i64>) -> View {
        let connected = self.heard.is_some_and(|t| t.elapsed() < Duration::from_secs(HEARTBEAT * 3));
        if !connected || !self.live { return View { connected, ..Default::default() } }
        View { connected, game: Some(self.key.clone()), midway: self.midway, hero: id(&self.hero).unwrap_or(0), enemies: self.enemies().into_iter().filter_map(id).collect(), ..Default::default() }
    }
}

/// Listens on this PC only. Web pages can't feed it: browsers always send an Origin header with a POST.
pub fn listen(game: impl std::ops::Deref<Target = Mutex<Game>> + Send + 'static) -> io::Result<()> {
    let server = tiny_http::Server::http(("127.0.0.1", PORT)).map_err(io::Error::other)?;
    std::thread::spawn(move || for mut r in server.incoming_requests() {
        let ok = *r.method() == tiny_http::Method::Post && !r.headers().iter().any(|h| h.field.equiv("Origin"));
        let mut body = Vec::new();
        if ok && r.as_reader().take(4 << 20).read_to_end(&mut body).is_ok() {
            if let Ok(v) = serde_json::from_slice(&body) { game.lock().unwrap().update(&v) }
        }
        let _ = r.respond(tiny_http::Response::empty(if ok { 200 } else { 403 }));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn packet(id: &str, time: i64, hero: &str, icons: &[(&str, i64, &str, i64)]) -> Value {
        let m: serde_json::Map<_, _> = icons.iter().enumerate().map(|(i, (image, team, name, x))| (format!("o{i}"), json!({ "image": image, "team": team, "unitname": format!("npc_dota_hero_{name}"), "xpos": x, "ypos": x }))).collect();
        json!({ "map": { "matchid": id, "game_time": time }, "player": { "team_name": "radiant", "activity": "playing" }, "hero": { "name": format!("npc_dota_hero_{hero}") }, "minimap": m })
    }
    const E: &str = "minimap_enemyicon";
    const A: &str = "minimap_herocircle";

    #[test]
    fn enemies_fill_in_and_survive_the_fog() {
        let mut g = Game::default();
        g.update(&packet("7", 1, "axe", &[(E, 3, "lina", 5), (A, 2, "lion", 5)]));
        assert!(g.enemies().is_empty(), "one sighting isn't enough");
        g.update(&packet("7", 2, "axe", &[(E, 3, "lina", 5)]));
        g.update(&packet("7", 3, "axe", &[]));
        assert_eq!((g.hero.as_str(), g.enemies()), ("axe", vec!["lina"]));
    }
    #[test]
    fn ignores_decoys_and_illusions() {
        let mut g = Game::default();
        for t in 0..9 { g.update(&packet("7", t, "axe", &[("minimap_plaincircle", 3, "muerta", 5), (E, 3, "kez", 0), (A, 2, "lion", 5), (E, 3, "axe", 5)])) }
        for t in 9..12 { g.update(&packet("7", t, "axe", &[(E, 3, "lion", 5), (A, 2, "lion", 5)])) }
        assert!(g.enemies().is_empty());
    }
    #[test]
    fn new_match_starts_clean() {
        let mut g = Game::default();
        for t in 100..102 { g.update(&packet("7", t, "axe", &[(E, 3, "lina", 5)])) }
        g.update(&packet("8", 1, "", &[]));
        assert_eq!((g.hero.as_str(), g.enemies().len(), g.key.as_str()), ("", 0, "8"));
        for t in 100..102 { g.update(&packet("0", t, "axe", &[(E, 3, "lina", 5)])) }
        assert_eq!(g.enemies().len(), 1);
        g.update(&packet("0", 1, "axe", &[]));
        assert!(g.enemies().is_empty(), "a second bot game");
    }
    #[test]
    fn menus_and_spectating_are_not_live() {
        let mut g = Game::default();
        g.update(&json!({ "provider": {}, "player": {} }));
        assert!(!g.live && g.heard.is_some());
        g.update(&json!({ "map": { "matchid": "7" }, "player": { "team_name": "spectator", "activity": "playing" } }));
        assert!(!g.live);
        g.update(&json!([1, "x"]));
        assert!(!g.live);
    }
    #[test]
    fn reads_steam_libraries() { assert_eq!(library_paths("\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam Games\"\n\t}"), ["D:\\Steam Games"]) }
}
