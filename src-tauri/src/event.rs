//! Midway of Madness, Dota's co-op event mode: which heroes, items, skills and teammates win.
//! Built from Valve's own match feed, sampled evenly over the last few days. The feed has each run's result,
//! final items and skill order. It doesn't have the difficulty, souvenirs or augments.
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
struct Item { key: String, name: String, cost: i64, icon: String, antique: bool, parts: Vec<i64> }
#[derive(Deserialize)]
struct Ability { name: String, icon: String }
#[derive(Deserialize)]
struct Names { items: HashMap<i64, Item>, abilities: HashMap<i64, Ability> }
/// Taken from the event's own game files, because no public item list includes its items.
static NAMES: LazyLock<Names> = LazyLock::new(|| serde_json::from_str(include_str!("event-data.json")).expect("event data"));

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
            "build": build.iter().map(show).collect::<Vec<_>>(), "backups": backups, "weak": weak,
            "skills": h.skills.iter().map(|a| json!({ "name": NAMES.abilities[a].name, "icon": NAMES.abilities[a].icon })).collect::<Vec<_>>(),
            "mates": h.mates.iter().take(6).map(|(b, n, r)| json!({ "id": b, "games": n, "rate": r })).collect::<Vec<_>>() })
    }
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
