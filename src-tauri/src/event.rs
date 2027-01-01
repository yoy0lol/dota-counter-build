//! Midway of Madness, Dota's co-op event mode: which heroes, items, skills and teammates win.
//! Built from Valve's own match feed, sampled evenly over the last few days. The feed has each run's result,
//! final items and skill order, but not souvenirs, augments or purchase times. Souvenir and augment results come from
//! midwaystats.com, and purchases per round from runs parsed by OpenDota (tools/rounds.py).
use rusqlite::{params, Connection, Result as Sql};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, sync::LazyLock};

/// About 2.35 million matches of all kinds get a sequence number each day. One call covers 100 of them, so
/// one call per STEP over DAYS is about 290 calls, half of whose matches are event runs.
pub const STEP: i64 = 40_000;
const PER_DAY: i64 = 2_350_000;
const DAYS: i64 = 5;
/// Runs that ended below this level never reached the final fight, so their items say little.
const FINAL_LEVEL: i64 = 25;
const PRIOR: f64 = 60.0;

#[derive(Deserialize)]
struct Item {
    key: String, name: String, cost: i64, icon: String, antique: bool, parts: Vec<i64>,
    #[serde(default)] attrs: Vec<String>, #[serde(default)] text: Vec<(String, String)>, #[serde(default)] into: Vec<i64>,
    #[serde(default)] cd: String, #[serde(default)] mp: String,
}
#[derive(Deserialize)]
struct Ability { name: String, icon: String }
#[derive(Deserialize)]
struct Souvenir { name: String, text: String }
#[derive(Deserialize)]
struct Node { r#type: String, cost: i64, name: String, text: String }
#[derive(Deserialize)]
struct Path { name: String, nodes: Vec<Node> }
#[derive(Deserialize)]
struct Names { items: HashMap<i64, Item>, abilities: HashMap<i64, Ability>, souvenirs: HashMap<String, Souvenir>, perks: Vec<Path> }
/// Taken from the event's own game files, because no public item list includes its items.
static NAMES: LazyLock<Names> = LazyLock::new(|| serde_json::from_str(include_str!("event-data.json")).expect("event data"));

/// What players bought at each shop visit, from replays OpenDota has read. Made once by tools/rounds.py.
static ROUNDS: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("event-rounds.json")).expect("event rounds"));

fn boots(i: &Item) -> bool { ["boots", "treads", "greaves", "slippers_of", "sabatons"].iter().any(|b| i.key.contains(b)) }
fn counts(id: i64) -> bool { NAMES.items.get(&id).is_some_and(|i| i.cost >= 2500 || (boots(i) && i.cost >= 1000)) }
/// Everything an item is built from, at any depth.
fn parts(id: i64) -> HashSet<i64> {
    let (mut out, mut todo) = (HashSet::new(), vec![id]);
    while let Some(i) = todo.pop() { for p in NAMES.items.get(&i).into_iter().flat_map(|i| &i.parts) { if out.insert(*p) { todo.push(*p) } } }
    out
}
fn info(id: i64) -> Value {
    match NAMES.items.get(&id) { Some(i) => json!({ "id": id, "name": i.name, "icon": i.icon, "cost": i.cost }), None => json!({ "id": id, "name": "Unknown", "icon": "", "cost": 0 }) }
}

pub fn create(db: &Connection) -> Sql<()> {
    db.execute_batch("create table if not exists event_run(id integer primary key, slot int, start int, win int, level int, players text);
        create table if not exists event_slot(slot integer primary key);")
}

/// Which parts of the feed still have to be fetched, spread out so that any partial download is a fair sample.
/// Also forgets what has become too old.
pub fn missing(db: &Connection, newest: i64) -> Sql<Vec<i64>> {
    let (last, first) = (newest / STEP - 1, (newest - DAYS * PER_DAY) / STEP);
    db.execute("delete from event_run where slot < ?", [first])?;
    db.execute("delete from event_slot where slot < ?", [first])?;
    let have: HashSet<i64> = db.prepare("select slot from event_slot")?.query_map([], |r| r.get(0))?.collect::<Sql<_>>()?;
    let mut out: Vec<i64> = (first..=last).filter(|s| !have.contains(s)).collect();
    out.sort_by_key(|s| s.wrapping_mul(2_654_435_761) & 0xffff_ffff);
    Ok(out)
}

pub fn save(db: &mut Connection, slot: i64, matches: &[Value]) -> Sql<()> {
    let tx = db.transaction()?;
    for m in matches {
        let Some(ps) = m["players"].as_array() else { continue };
        // Full parties only, and nobody who abandoned.
        if m["lobby_type"] != 12 || m["game_mode"] != 19 || m["human_players"] != 4 || ps.len() != 4 || ps.iter().any(|p| p["leaver_status"].as_i64().unwrap_or(0) > 1) { continue }
        let (Some(id), Some(win)) = (m["match_id"].as_i64(), m["radiant_win"].as_bool()) else { continue };
        let players: Vec<Value> = ps.iter().map(|p| {
            let items: Vec<i64> = (0..6).filter_map(|i| p[format!("item_{i}")].as_i64()).filter(|i| *i > 0).collect();
            let skills: Vec<i64> = p["ability_upgrades"].as_array().into_iter().flatten().filter_map(|a| a["ability"].as_i64()).collect();
            json!([p["hero_id"], p["net_worth"].as_i64().unwrap_or(0), items, skills])
        }).collect();
        let level = ps.iter().filter_map(|p| p["level"].as_i64()).max().unwrap_or(0);
        tx.execute("insert or ignore into event_run values(?,?,?,?,?,?)", params![id, slot, m["start_time"].as_i64(), win, level, json!(players).to_string()])?;
    }
    tx.execute("insert or ignore into event_slot values(?)", [slot])?;
    tx.commit()
}

type Player = (i64, i64, Vec<i64>, Vec<i64>); // hero, net worth, items, skills
pub struct Run { start: i64, win: bool, level: i64, players: Vec<Player> }
pub fn load(db: &Connection) -> Sql<Vec<Run>> {
    let mut q = db.prepare("select start, win, level, players from event_run")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?;
    let mut out = Vec::new();
    for r in rows {
        let (start, win, level, players) = r?;
        if let Ok(players) = serde_json::from_str(&players) { out.push(Run { start, win, level, players }) }
    }
    Ok(out)
}

#[derive(Clone, Copy, Default)]
struct Tally { n: f64, wins: f64 }
impl Tally { fn add(&mut self, win: bool) { self.n += 1.0; self.wins += win as i32 as f64 } fn rate(&self) -> f64 { if self.n > 0.0 { self.wins / self.n } else { 0.0 } } }
#[derive(Clone, Copy)]
struct Pick { id: i64, n: f64, share: f64, in_wins: f64, lift: f64 }
#[derive(Default)]
struct Hero { runs: Tally, finals: Tally, picks: Vec<Pick>, skills: Vec<i64>, mates: Vec<(i64, f64, f64)> }
pub struct Model { runs: usize, all: Tally, finals: Tally, from: i64, to: i64, heroes: HashMap<i64, Hero> }

/// Rich runs win far more often, so an item is only compared with players who were about as rich.
fn wealth(net: i64) -> i64 { (net / 2500).clamp(4, 15) }

impl Model {
    pub fn build(runs: &[Run]) -> Self {
        let mut m = Model { runs: runs.len(), all: Tally::default(), finals: Tally::default(), from: i64::MAX, to: 0, heroes: HashMap::new() };
        let mut rich: HashMap<i64, Tally> = HashMap::new();
        for r in runs {
            m.all.add(r.win);
            m.from = m.from.min(r.start);
            m.to = m.to.max(r.start);
            let end = r.level >= FINAL_LEVEL;
            if end { m.finals.add(r.win) }
            for p in &r.players {
                let h = m.heroes.entry(p.0).or_default();
                h.runs.add(r.win);
                if end { h.finals.add(r.win); rich.entry(wealth(p.1)).or_default().add(r.win) }
            }
        }
        // How much better or worse than equally rich players each finisher did.
        let over = |r: &Run, p: &Player| { let t = rich[&wealth(p.1)]; r.win as i32 as f64 - (t.wins + 7.0) / (t.n + 10.0) };
        let finishers = || runs.iter().filter(|r| r.level >= FINAL_LEVEL).flat_map(|r| r.players.iter().map(move |p| (r, p)));
        let mut mean: HashMap<i64, f64> = HashMap::new();
        for (r, p) in finishers() { *mean.entry(p.0).or_default() += over(r, p) / m.heroes[&p.0].finals.n }
        let mut own: HashMap<(i64, i64), (f64, f64, f64)> = HashMap::new(); // (hero, item) -> players, sum of over, wins
        let mut any: HashMap<i64, (f64, f64)> = HashMap::new();
        for (r, p) in finishers() {
            let d = over(r, p) - mean[&p.0];
            for i in p.2.iter().copied().filter(|i| counts(*i)).collect::<HashSet<_>>() {
                let o = own.entry((p.0, i)).or_default();
                *o = (o.0 + 1.0, o.1 + d, o.2 + r.win as i32 as f64);
                let a = any.entry(i).or_default();
                *a = (a.0 + 1.0, a.1 + d);
            }
        }
        for ((hero, id), (n, sum, wins)) in own {
            // Small samples lean on how the item does for every other hero.
            let (an, asum) = any[&id];
            let prior = (asum - sum) / (an - n + PRIOR);
            let h = m.heroes.get_mut(&hero).unwrap();
            h.picks.push(Pick { id, n, share: n / h.finals.n, in_wins: wins / h.finals.wins.max(1.0), lift: (sum + PRIOR * prior) / (n + PRIOR) });
        }
        m.skills(runs);
        m.mates(runs);
        m
    }

    /// The usual order of skill points among winners: each point at its median position.
    fn skills(&mut self, runs: &[Run]) {
        let mut at: HashMap<i64, HashMap<(i64, usize), Vec<usize>>> = HashMap::new();
        let mut n: HashMap<i64, usize> = HashMap::new();
        for r in runs.iter().filter(|r| r.win && r.level >= FINAL_LEVEL) {
            for p in &r.players {
                *n.entry(p.0).or_default() += 1;
                let mut nth: HashMap<i64, usize> = HashMap::new();
                for (pos, a) in p.3.iter().filter(|a| NAMES.abilities.get(a).is_some_and(|x| !x.icon.is_empty() || x.name != "Special Bonus Attributes")).enumerate() {
                    let k = nth.entry(*a).or_default();
                    *k += 1;
                    at.entry(p.0).or_default().entry((*a, *k)).or_default().push(pos);
                }
            }
        }
        for (hero, points) in at {
            let mut order: Vec<(f64, usize, i64)> = points.into_iter().filter(|(_, v)| v.len() * 2 >= n[&hero]).map(|((a, k), v)| (v.iter().sum::<usize>() as f64 / v.len() as f64, k, a)).collect();
            order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            self.heroes.get_mut(&hero).unwrap().skills = order.into_iter().map(|x| x.2).collect();
        }
    }

    /// Teammates a hero wins more with than the two heroes' own win rates explain.
    fn mates(&mut self, runs: &[Run]) {
        let base = self.all.rate();
        let own = |h: i64| self.heroes[&h].runs.rate() - base;
        let mut pairs: HashMap<(i64, i64), (f64, f64)> = HashMap::new();
        for r in runs {
            for a in &r.players { for b in &r.players { if a.0 != b.0 {
                let e = pairs.entry((a.0, b.0)).or_default();
                *e = (e.0 + 1.0, e.1 + r.win as i32 as f64 - (base + own(a.0) + own(b.0)));
            } } }
        }
        let rated: Vec<_> = pairs.into_iter().filter(|(_, v)| v.0 >= 25.0).map(|((a, b), (n, sum))| (a, b, n, (base + own(a) + own(b) + sum / (n + 100.0)).clamp(0.0, 1.0))).collect();
        for (a, b, n, rate) in rated { self.heroes.get_mut(&a).unwrap().mates.push((b, n, rate)) }
        for h in self.heroes.values_mut() { h.mates.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0))) }
    }

    pub fn list(&self) -> Value {
        let mut h: Vec<_> = self.heroes.iter().filter(|(_, h)| h.runs.n >= 30.0).collect();
        h.sort_by(|a, b| b.1.runs.rate().total_cmp(&a.1.runs.rate()).then(a.0.cmp(b.0)));
        json!({ "runs": self.runs, "rate": self.all.rate(), "from": self.from, "to": self.to,
            "heroes": h.iter().map(|(id, h)| json!({ "id": id, "runs": h.runs.n, "rate": h.runs.rate() })).collect::<Vec<_>>() })
    }

    fn six(&self, h: &Hero) -> Vec<Pick> {
        // Items the shop rarely offers this hero, or few winners choose, need a bigger edge to get in.
        // Anything that wins less than usual only fills a slot nothing better can.
        let score = |p: &Pick| p.lift + 0.03 * p.share.ln() - if p.lift < 0.0 { 1.0 } else { 0.0 };
        let mut c: Vec<Pick> = h.picks.iter().copied().filter(|p| p.n >= 15.0 && p.share >= 0.06).collect();
        c.sort_by(|a, b| score(b).total_cmp(&score(a)).then(a.id.cmp(&b.id)));
        let mut out: Vec<Pick> = Vec::new();
        for p in c {
            if out.len() == 6 { break }
            let clash = |o: &Pick| (boots(&NAMES.items[&p.id]) && boots(&NAMES.items[&o.id])) || parts(o.id).contains(&p.id) || parts(p.id).contains(&o.id);
            if !out.iter().any(clash) { out.push(p) }
        }
        out
    }

    pub fn hero(&self, id: i64) -> Value {
        let Some(h) = self.heroes.get(&id) else { return Value::Null };
        let usual = h.finals.rate();
        let show = |p: &Pick| {
            let mut v = info(p.id);
            v["share"] = json!(p.in_wins);
            v["games"] = json!(p.n);
            v["rate"] = json!((usual + p.lift).clamp(0.0, 1.0));
            v["antique"] = json!(NAMES.items[&p.id].antique);
            v["parts"] = NAMES.items[&p.id].parts.iter().filter(|i| NAMES.items.get(i).is_some_and(|x| !x.key.starts_with("recipe"))).map(|i| info(*i)).collect();
            v
        };
        let mut build = self.six(h);
        let chosen: HashSet<i64> = build.iter().map(|p| p.id).collect();
        // The feed has no purchase times. Boots first, then by price, because later shops sell the expensive items.
        build.sort_by_key(|p| (!boots(&NAMES.items[&p.id]), NAMES.items[&p.id].cost, p.id));
        let mut rest: Vec<&Pick> = h.picks.iter().filter(|p| p.n >= 15.0 && p.share >= 0.05 && !chosen.contains(&p.id)).collect();
        rest.sort_by(|a, b| b.lift.total_cmp(&a.lift).then(a.id.cmp(&b.id)));
        let backups: Vec<Value> = rest.iter().filter(|p| p.lift >= 0.01).take(6).map(|p| show(p)).collect();
        let weak: Vec<Value> = rest.iter().rev().filter(|p| p.lift <= -0.02 && p.share >= 0.1).take(4).map(|p| show(p)).collect();
        json!({ "id": id, "runs": h.runs.n, "rate": h.runs.rate(), "all": self.all.rate(), "finals": h.finals.n, "finalRate": usual,
            "perks": perks(self.lean(h), MELEE.contains(&id)), "rounds": rounds(id),
            "build": build.iter().map(show).collect::<Vec<_>>(), "backups": backups, "weak": weak,
            "skills": h.skills.iter().map(|a| json!({ "name": NAMES.abilities[a].name, "icon": NAMES.abilities[a].icon })).collect::<Vec<_>>(),
            "mates": h.mates.iter().take(6).map(|(b, n, r)| json!({ "id": b, "games": n, "rate": r })).collect::<Vec<_>>() })
    }
}

impl Model {
    /// How much a hero's winners rely on attacks rather than spells: 1 is all attacks, 0 is all spells.
    fn lean(&self, h: &Hero) -> f64 {
        let has = |i: &Item, w: &[&str]| i.attrs.iter().any(|a| w.iter().any(|w| a.contains(w)) && !a.contains("Spell Lifesteal"));
        let (mut hit, mut cast) = (1.0, 1.0);
        for p in &h.picks {
            let i = &NAMES.items[&p.id];
            if has(i, &["Attack Speed", " Damage", "Lifesteal", "Attack Range"]) { hit += p.in_wins * 10.0 }
            if has(i, &["Spell Amp", "Mana Regen", "Intelligence", "Cooldown Reduction", "Cast Range"]) { cast += p.in_wins * 10.0 }
        }
        hit / (hit + cast)
    }
}

const MELEE: [i64; 14] = [2, 23, 55, 70, 71, 95, 98, 104, 126, 129, 135, 136, 145, 155];

/// What one perk is worth. No public data records which perks a run had, so these weights are a judgement:
/// extra lives and shop slots first, then whatever fits how the hero deals damage.
fn worth(path: &str, i: usize, lean: f64, melee: bool, luck: bool) -> f64 {
    let (hit, cast) = (0.2 + lean * 1.1, 0.2 + (1.0 - lean) * 1.1);
    let v = match path {
        "Resources" => [1.0, 0.3 + 0.4 * cast, 0.3, 5.5, 0.6, 0.4 + 0.9 * cast, 2.2, 7.5][i],
        "Power" => [1.3, 1.3, 1.0, 3.0, 1.3, 1.9, 1.6, 4.2][i],
        "Attack" => hit * [1.0, 0.9, 0.8, if melee { 1.5 } else { 2.9 }, 1.9, 1.9, 1.3, 6.5][i],
        "Spells" => cast * [0.7, 1.1, 0.7, 3.7, 1.2, 3.4, 1.2, 6.0][i],
        "Survival" => (if melee { 1.25 } else { 1.0 }) * [0.5, 0.4, 0.9, 2.0, 0.4, 0.9, 0.4, 3.0][i],
        "Shop" => [0.5, 0.4, 0.5, 2.8, 1.5, 0.9, 1.4, 6.8][i],
        "Discounts" => [0.3, 0.2, 0.3, 2.5, 0.4, 0.8, 0.4, 4.5][i],
        _ => [0.5, 0.5, 0.5, 2.6, 1.0, 1.0, 1.0, 4.5][i],
    };
    v * match (luck, path) { (true, "Fortune") => 2.2, (true, "Shop") => 1.6, _ => 1.0 }
}

/// The order to buy perks in. Each path has to be bought from its start, so the next purchase is the stretch
/// of a path that gives the most per point.
fn order(lean: f64, melee: bool, luck: bool) -> Vec<(usize, usize)> {
    let mut at = vec![0; NAMES.perks.len()];
    let mut out = Vec::new();
    while let Some((p, end, _)) = NAMES.perks.iter().enumerate().flat_map(|(p, path)| {
        let (from, mut cost, mut v) = (at[p], 0, 0.0);
        (from..path.nodes.len()).map(|i| { cost += path.nodes[i].cost; v += worth(&path.name, i, lean, melee, luck); (p, i + 1, v / cost as f64) }).collect::<Vec<_>>()
    }).max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0))) {
        out.extend((at[p]..end).map(|i| (p, i)));
        at[p] = end;
    }
    out
}
fn perks(lean: f64, melee: bool) -> Value {
    json!({ "lean": lean, "best": order(lean, melee, false), "luck": order(lean, melee, true) })
}
/// The perk tree itself, the same for every hero.
pub fn tree() -> Value {
    NAMES.perks.iter().map(|p| json!({ "name": p.name, "nodes": p.nodes.iter().map(|n| json!({ "type": n.r#type, "cost": n.cost, "name": n.name, "text": n.text })).collect::<Vec<_>>() })).collect()
}

fn rounds(hero: i64) -> Value {
    let (r, h) = (&*ROUNDS, &ROUNDS["heroes"][hero.to_string()]);
    if h.is_null() { return Value::Null }
    let shops: Vec<Value> = r["shops"].as_array().into_iter().flatten().enumerate().map(|(s, shop)| {
        let items: Vec<Value> = h["shops"][s].as_array().into_iter().flatten().filter_map(|i| {
            let mut v = info(i[0].as_i64()?);
            v["share"] = i[1].clone();
            v["edge"] = i[2].clone();
            v["games"] = i[3].clone();
            Some(v)
        }).collect();
        json!({ "name": shop["name"], "after": shop["after"], "gold": h["gold"][s], "max": shop["max"], "items": items })
    }).collect();
    json!({ "runs": h["runs"], "wins": h["wins"], "from": r["from"], "to": r["to"], "shops": shops })
}

/// Everything about one item: what it gives, what it's made of, and what it can become.
pub fn item(id: i64) -> Value {
    let Some(i) = NAMES.items.get(&id) else { return Value::Null };
    fn made(id: i64, depth: usize) -> Value {
        let mut v = info(id);
        let Some(i) = NAMES.items.get(&id) else { return v };
        let parts: Vec<&i64> = i.parts.iter().filter(|p| !NAMES.items.get(p).is_some_and(|x| x.key.starts_with("recipe"))).collect();
        if depth < 4 { v["parts"] = parts.iter().map(|p| made(**p, depth + 1)).collect() }
        v["recipe"] = json!(if parts.is_empty() { 0 } else { (i.cost - parts.iter().filter_map(|p| NAMES.items.get(p)).map(|p| p.cost).sum::<i64>()).max(0) });
        v
    }
    let mut v = made(id, 0);
    v["attrs"] = json!(i.attrs);
    v["text"] = json!(i.text);
    v["cd"] = json!(i.cd);
    v["mp"] = json!(i.mp);
    v["antique"] = json!(i.antique);
    v["into"] = i.into.iter().filter(|j| NAMES.items.get(j).is_some_and(|x| !x.name.is_empty())).map(|j| info(*j)).collect();
    v
}

/// Ranks souvenirs and augments from midwaystats' published numbers. Small samples lean toward the hero's usual rate.
/// Icons for souvenirs and augments that Valve's image server doesn't have. They ship with the app, in ui/event.
#[derive(Deserialize)]
struct Art { art: HashSet<String>, souvenirs: HashMap<String, String> }
static ART: LazyLock<Art> = LazyLock::new(|| serde_json::from_str(include_str!("event-art.json")).expect("event-art.json"));

/// "event/name" for an icon that ships with the app, "abilities/name" for one from Valve's server.
fn icon(img: &str) -> Option<String> {
    let name = img.rsplit('/').next()?.split('.').next()?;
    if ART.art.contains(name) { return Some(format!("event/{name}")) }
    (img.contains("/abilities/") && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| format!("abilities/{name}"))
}

/// Augments that go in an item instead of changing an ability. The stats site lists these without an explanation.
fn socketed(key: &str) -> Option<&'static str> {
    Some(match key {
        "item_stat_bonus" => "Goes in an item's socket. Raises that item's stats and passive effects by 25 / 50 / 75 / 100%",
        "item_active_bonus" => "Goes in an item's socket. Raises the values of that item's active ability by 30 / 55 / 80 / 105%",
        "item_extra_charge" => "Goes in an item's socket. Gives that item's active ability a second charge. Top level only",
        "support_all" => "Goes in an item's socket. Makes every other augment in that item 0 / 15 / 25 / 35% stronger",
        "support_adjacent" => "Goes in an item's socket. Makes the augments directly above and below it 25 / 50 / 75 / 100% stronger",
        _ => return None,
    })
}

pub fn extras(v: &Value) -> Option<Value> {
    let clean = |k: &str, cut: &str| k.strip_prefix(cut).map(str::to_string);
    let (s, a) = (&v["souvenirs"], &v["augments"]);
    let rank = |rows: &Value, usual: f64, prior: f64| -> Vec<(f64, f64, Value)> {
        let mut out: Vec<_> = rows.as_array().into_iter().flatten().filter_map(|r| {
            let (n, rate) = (r["runs"].as_f64()?, r["win_rate"].as_f64()?);
            Some(((rate * n + usual * prior) / (n + prior), n, r.clone()))
        }).collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out
    };
    let (su, au) = (s["win_rate"].as_f64()?, a["win_rate"].as_f64()?);
    let show = |(rate, n, r): &(f64, f64, Value)| {
        let k = clean(r["key"].as_str()?, "item_dark_carnival_relic_")?;
        let known = NAMES.souvenirs.get(&k);
        let name = known.map(|x| x.name.as_str()).filter(|n| !n.is_empty()).or(r["name"].as_str())?;
        let art = ART.souvenirs.get(&k).map(|a| format!("event/{a}")).or_else(|| icon(r["img"].as_str()?));
        Some(json!({ "name": name, "icon": art, "text": known.map_or("", |x| &x.text), "rate": rate, "games": n, "share": r["pick_rate"] }))
    };
    let souvenirs: Vec<Value> = rank(&s["starting"], su, 80.0).iter().filter(|x| x.1 >= 40.0).filter_map(show).collect();
    let later: Vec<Value> = rank(&s["later"], s["later_win_rate"].as_f64().unwrap_or(su), 80.0).iter().filter(|x| x.1 >= 40.0).filter_map(show).collect();
    let augments: Vec<Value> = rank(&a["rows"], au, 80.0).iter().filter_map(|(rate, n, r)| {
        let k = clean(r["key"].as_str()?, "item_dark_carnival_affix_")?;
        // Curses come with a souvenir, and carnival characters hand out theirs at random, so neither is a choice.
        if k.starts_with("eldritch_") || k.starts_with("event_npc_") || *n < 60.0 { return None }
        let gives = socketed(&k).map_or_else(|| r["attrs"].clone(), |t| json!([t]));
        let of = k.strip_prefix("relic_").and_then(|k| NAMES.souvenirs.iter().filter(|(s, _)| k.starts_with(s.as_str())).max_by_key(|(s, _)| s.len())).map(|(_, s)| s.name.clone());
        Some(json!({ "name": r["name"].as_str()?.replace(":\\N", ""), "gives": gives, "level": r["level"], "rate": rate, "games": n, "share": r["pick_rate"], "needs": of, "icon": r["img"].as_str().and_then(icon) }))
    }).collect();
    Some(json!({ "updated": v["updated"], "souvenirs": souvenirs, "later": later, "augments": augments, "souvenirRate": su, "augmentRate": au, "souvenirRuns": s["runs"], "augmentRuns": a["runs"] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAEDALUS: i64 = 141;
    const TREADS: i64 = 12326;
    const POWER_TREADS: i64 = 63;
    const SATANIC: i64 = 156;

    fn run(i: i64, win: bool, items: &[i64], net: i64) -> Run {
        Run { start: i, win, level: 26, players: vec![(1, net, items.to_vec(), vec![]), (2, net, vec![], vec![]), (3, net, vec![], vec![]), (4, net, vec![], vec![])] }
    }
    #[test]
    fn expensive_items_get_no_credit_for_wealth() {
        // Rich runs win 80%, poor ones 40%. Satanic is only bought when rich but adds nothing; Daedalus helps at equal wealth.
        let mut runs = Vec::new();
        for i in 0..1000 {
            let (rich, dae) = (i % 2 == 0, i / 2 % 2 == 0);
            let chance = if rich { 7 } else { 3 } + if dae { 2 } else { 0 };
            let mut items = Vec::new();
            if rich { items.push(SATANIC) }
            if dae { items.push(DAEDALUS) }
            runs.push(run(i, i / 4 % 10 < chance, &items, if rich { 30_000 } else { 15_000 }));
        }
        let m = Model::build(&runs);
        let lift = |id| m.heroes[&1].picks.iter().find(|p| p.id == id).unwrap().lift;
        assert!(lift(SATANIC).abs() < 0.03, "{}", lift(SATANIC));
        assert!(lift(DAEDALUS) > 0.06, "{}", lift(DAEDALUS));
    }
    #[test]
    fn rounds_cover_every_hero_with_known_items() {
        let shops = ROUNDS["shops"].as_array().unwrap();
        assert_eq!(shops.len(), 11);
        let heroes = ROUNDS["heroes"].as_object().unwrap();
        assert_eq!(heroes.len(), 31);
        for (id, h) in heroes {
            assert_eq!(h["shops"].as_array().unwrap().len(), 11, "hero {id}");
            for row in h["shops"].as_array().unwrap().iter().flat_map(|s| s.as_array().unwrap()) {
                assert!(!item(row[0].as_i64().unwrap()).is_null(), "hero {id}: {row}");
                assert!((0.0..=1.0).contains(&row[1].as_f64().unwrap()));
            }
        }
    }
    #[test]
    fn icons_are_all_in_the_app() {
        for a in &ART.art { assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../ui/event/{a}.webp")).exists(), "{a}"); }
        for k in NAMES.souvenirs.keys() { assert!(ART.art.contains(&ART.souvenirs[k]), "{k}"); }
        assert_eq!(icon("/event/dark_carnival_affix_support_all.webp").as_deref(), Some("event/dark_carnival_affix_support_all"));
        assert_eq!(icon("https://cdn/abilities/axe_berserkers_call.png").as_deref(), Some("abilities/axe_berserkers_call"));
        assert_eq!(icon("https://elsewhere/x.png"), None);
    }
    #[test]
    fn perks_follow_each_path_and_the_hero() {
        for luck in [false, true] {
            let o = order(0.9, false, luck);
            assert_eq!(o.len(), 64);
            let mut at = [0; 8];
            for (p, i) in &o { assert_eq!(at[*p], *i); at[*p] += 1 }
        }
        let spent = |lean: f64, name: &str| order(lean, false, false).iter().scan(0, |s, x| { *s += NAMES.perks[x.0].nodes[x.1].cost; Some((*s, x.0)) }).filter(|(s, p)| *s <= 40 && NAMES.perks[*p].name == name).count();
        assert!(spent(0.9, "Attack") > spent(0.1, "Attack"));
        assert!(spent(0.1, "Spells") > spent(0.9, "Spells"));
        assert_eq!(NAMES.perks.iter().flat_map(|p| &p.nodes).map(|n| n.cost).sum::<i64>(), 146);
    }
    #[test]
    fn items_break_down_into_their_parts() {
        let e = item(100);
        assert_eq!(e["name"], "Eul's Scepter of Divinity");
        assert_eq!(e["parts"].as_array().unwrap().len(), 3);
        assert_eq!(e["recipe"], 675);
        assert!(e["into"].as_array().unwrap().iter().any(|i| i["name"] == "Wind Waker"));
        for (id, i) in &NAMES.items { for p in &i.parts { assert!(NAMES.items.contains_key(p), "{id} {p}") } }
    }
    #[test]
    fn rare_souvenirs_dont_outrank_proven_ones() {
        let row = |k: &str, n: i64, r: f64| json!({ "key": k, "name": "x", "runs": n, "win_rate": r, "pick_rate": 0.1, "level": 2.0, "attrs": [], "img": "" });
        let v = json!({ "updated": "", "souvenirs": { "runs": 3000, "win_rate": 0.6, "later_win_rate": 0.6, "later": [], "starting": [row("item_dark_carnival_relic_side_gunner", 41, 0.72), row("item_dark_carnival_relic_spread_shooter", 1763, 0.68)] },
            "augments": { "runs": 3000, "win_rate": 0.6, "rows": [row("item_dark_carnival_affix_eldritch_agility", 900, 0.9), row("item_dark_carnival_affix_relic_spread_shooter_extra_targets", 900, 0.7)] } });
        let e = extras(&v).unwrap();
        assert_eq!(e["souvenirs"][0]["name"], "Spread Shooter");
        assert_eq!(e["augments"].as_array().unwrap().len(), 1);
        assert_eq!(e["augments"][0]["needs"], "Spread Shooter");
    }
    #[test]
    fn one_pair_of_boots_and_no_leftover_parts() {
        let runs: Vec<Run> = (0..200).map(|i| run(i, i % 3 > 0, if i % 2 == 0 { &[TREADS, DAEDALUS] } else { &[POWER_TREADS, DAEDALUS] }, 25_000)).collect();
        let m = Model::build(&runs);
        let ids: Vec<i64> = m.six(&m.heroes[&1]).iter().map(|p| p.id).collect();
        assert_eq!(ids.iter().filter(|i| boots(&NAMES.items[i])).count(), 1);
        assert!(parts(TREADS).contains(&POWER_TREADS));
    }
    #[test]
    fn fetches_each_part_of_the_feed_once() {
        let mut db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let newest = 7_711_443_878;
        let todo = missing(&db, newest).unwrap();
        assert!((280..310).contains(&todo.len()), "{}", todo.len());
        assert!(todo.iter().all(|s| s * STEP + 100 < newest));
        let player = |h: i64| json!({ "hero_id": h, "net_worth": 20000, "item_0": 141, "level": 26, "leaver_status": 0, "ability_upgrades": [{ "ability": 5048 }] });
        let game = |id: i64, lobby: i64| json!({ "match_id": id, "lobby_type": lobby, "game_mode": 19, "human_players": 4, "radiant_win": true, "start_time": 5, "players": [player(1), player(2), player(3), player(4)] });
        save(&mut db, todo[0], &[game(1, 12), game(2, 7)]).unwrap();
        assert_eq!(load(&db).unwrap().len(), 1, "other game modes are skipped");
        assert_eq!(missing(&db, newest).unwrap().len(), todo.len() - 1);
        assert!(missing(&db, newest + 10 * PER_DAY).unwrap().len() > 280);
        assert_eq!(load(&db).unwrap().len(), 0, "old runs are dropped");
    }
}
