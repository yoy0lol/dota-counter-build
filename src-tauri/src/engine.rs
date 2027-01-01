//! Turns stored games into item rates, and adjusts them for an enemy lineup.
//!
//! For each item: start from how often winners on this hero and role end the game with it, then
//! multiply by one factor per enemy hero. A factor is (times bought) / (times expected) against that
//! enemy, pulled toward a prior when the sample is small. The prior is the same ratio measured over
//! every hero in that role group, so thin matchups borrow from the wider "who buys this into X" signal.
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

// Weights chosen by backtesting on held-out matches.
const OWN_WEIGHT: f64 = 80.0;
const POOL_WEIGHT: f64 = 40.0;
const PARTS: &[&str] = &[
    "platemail", "ultimate_orb", "demon_edge", "eagle", "reaver", "relic", "hyperstone",
    "mystic_staff", "oblivion_staff", "pers", "lesser_crit", "aghanims_shard_roshan",
];
const BOOTS: &[&str] = &[
    "power_treads", "phase_boots", "arcane_boots", "tranquil_boots", "guardian_greaves",
    "boots_of_bearing", "travel_boots", "travel_boots_2",
];

pub struct Item { pub key: String, pub name: String, pub cost: i64, pub boots: bool, pub full: bool, pub recipe: bool }
pub struct Ability { pub key: String, pub name: String, pub talent: bool }
pub struct Hero { pub attr: String, pub id: i64, pub key: String, pub name: String, pub talents: HashMap<i64, i64> }
pub struct Constants {
    pub items: HashMap<i64, Item>,
    pub abilities: HashMap<i64, Ability>,
    pub heroes: Vec<Hero>,
    /// (id, name), newest first
    pub versions: Vec<(i64, String)>,
    pub shard: i64,
    /// Neutral artifacts in the current rotation, and their tier counted from 0
    pub artifacts: HashMap<i64, usize>,
}
pub struct Row { pub game: i64, pub start: i64, pub dur: i64, pub hero: i64, pub pos: i64, pub inv: Vec<i64>, pub allies: Vec<i64>, pub enemies: Vec<i64> }
pub struct Guide { pub buys: Vec<(i64, i64)>, pub skills: Vec<i64> }
pub type Guides = HashMap<(i64, i64), Guide>;

impl Constants {
    pub fn parse(c: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let mut items = HashMap::new();
        for i in c["items"].as_array()? {
            let (Some(id), Some(key)) = (i["id"].as_i64(), i["shortName"].as_str()) else { continue };
            let s = &i["stat"];
            let recipe = s["isRecipe"].as_bool().unwrap_or(false) || key.starts_with("recipe_");
            let cost = s["cost"].as_i64().unwrap_or(0);
            let boots = !recipe && BOOTS.contains(&key);
            let full = boots || (!recipe && s["neutralItemTier"].is_null() && !PARTS.contains(&key) && cost >= 1400);
            let key = if recipe { "recipe".to_string() } else { key.to_string() };
            items.insert(id, Item { key, name: text(&i["displayName"]), cost, boots, full, recipe });
        }
        let abilities = c["abilities"].as_array()?.iter().filter_map(|a| Some((a["id"].as_i64()?, Ability {
            key: text(&a["name"]), name: a["language"]["displayName"].as_str().unwrap_or("Unknown").to_string(),
            talent: a["isTalent"].as_bool().unwrap_or(false),
        }))).collect();
        let heroes = c["heroes"].as_array()?.iter().filter_map(|h| Some(Hero {
            attr: text(&h["stats"]["primaryAttributeEnum"]), id: h["id"].as_i64()?, key: text(&h["shortName"]), name: h["displayName"].as_str()?.to_string(),
            talents: h["talents"].as_array().into_iter().flatten().filter_map(|t| Some((t["slot"].as_i64()?, t["abilityId"].as_i64()?))).collect(),
        })).collect();
        let mut versions: Vec<_> = c["gameVersions"].as_array()?.iter().filter_map(|v| Some((v["id"].as_i64()?, v["name"].as_str()?.to_string()))).collect();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        let shard = c["items"].as_array()?.iter().find(|i| i["shortName"] == "aghanims_shard")?["id"].as_i64()?;
        let artifacts = c["artifacts"].as_array().into_iter().flatten().filter_map(|i| Some((i["id"].as_i64()?, usize::try_from(i["neutral_item_tier"].as_i64()?).ok()?))).collect();
        Some(Self { items, abilities, heroes, versions, shard, artifacts })
    }
    pub fn info(&self, id: i64) -> Value {
        match self.items.get(&id) {
            Some(i) => json!({ "id": id, "key": i.key, "name": i.name, "cost": i.cost }),
            None => json!({ "id": id, "key": "", "name": "Unknown", "cost": 0 }),
        }
    }
}

type Slot = (i64, i64); // hero, position
#[derive(Default)]
struct Own { games: f64, bought: HashMap<i64, f64> }
#[derive(Default)]
pub struct Model {
    base: HashMap<Slot, IndexMap<i64, f64>>,
    count: HashMap<Slot, f64>,
    own: HashMap<(Slot, i64), Own>,
    pool: HashMap<(bool, i64), HashMap<i64, [f64; 2]>>,
    shard: HashMap<Slot, [f64; 2]>,
}
fn is_core(pos: i64) -> bool { pos <= 3 }

impl Model {
    pub fn build(rows: &[Row], guides: &Guides, shard_id: i64) -> Self {
        let mut m = Model::default();
        for r in rows {
            let k = (r.hero, r.pos);
            // The Shard is consumed on purchase, so it is only visible in games that have a purchase log.
            if let Some(g) = guides.get(&(r.game, r.hero)) {
                let s = m.shard.entry(k).or_default();
                s[1] += 1.0;
                if g.buys.iter().any(|b| b.0 == shard_id) { s[0] += 1.0 }
            }
            *m.count.entry(k).or_default() += 1.0;
            let b = m.base.entry(k).or_default();
            for i in &r.inv { *b.entry(*i).or_default() += 1.0 }
        }
        for (k, b) in &mut m.base { let n = m.count[k]; for c in b.values_mut() { *c /= n } }
        for r in rows {
            let k = (r.hero, r.pos);
            let thin = m.count[&k] < 30.0; // a rarely played role has no reliable baseline to compare with
            for e in &r.enemies {
                let o = m.own.entry((k, *e)).or_default();
                o.games += 1.0;
                for i in &r.inv { *o.bought.entry(*i).or_default() += 1.0 }
                if thin { continue }
                let p = m.pool.entry((is_core(r.pos), *e)).or_default();
                for (i, rate) in &m.base[&k] { p.entry(*i).or_default()[1] += rate }
                for i in &r.inv { p.entry(*i).or_default()[0] += 1.0 }
            }
        }
        m
    }
}

struct Scored { id: i64, boots: bool, base: f64, rate: f64, time: Option<i64>, why: Vec<(i64, f64)> }
impl Scored {
    fn lift(&self) -> f64 { self.rate - self.base }
}
fn desc(a: f64, b: f64) -> Ordering { b.partial_cmp(&a).unwrap_or(Ordering::Equal) }
fn median(mut v: Vec<i64>) -> Option<i64> { v.sort_unstable(); v.get(v.len() / 2).copied() }
fn top<K: Clone>(m: &IndexMap<K, u32>) -> Option<(K, u32)> {
    let mut best: Option<(&K, u32)> = None;
    for (k, n) in m { if best.is_none_or(|b| *n > b.1) { best = Some((k, *n)) } }
    best.map(|(k, n)| (k.clone(), n))
}

/// `held` is (game, hero) -> how many minutes the player held each neutral artifact.
pub struct Ctx { pub held: HashMap<(i64, i64), Vec<(i64, i64)>>, pub rows: Vec<Row>, pub guides: Guides, pub model: Model }

pub fn recommend(c: &Constants, ctx: &Ctx, hero: i64, wanted: i64, enemies: &[i64]) -> Value {
    let model = &ctx.model;
    let mine: Vec<&Row> = ctx.rows.iter().filter(|r| r.hero == hero).collect();
    let roles: Vec<(i64, usize)> = (1..=5).map(|p| (p, mine.iter().filter(|r| r.pos == p).count())).collect();
    let pos = if wanted > 0 { wanted } else { roles.iter().fold(roles[0], |a, b| if b.1 > a.1 { *b } else { a }).0 };
    let roles_json: Vec<Value> = roles.iter().map(|(p, n)| json!({ "pos": p, "games": n })).collect();
    let games: Vec<&Row> = mine.into_iter().filter(|r| r.pos == pos).collect();
    if games.is_empty() { return json!({ "hero": hero, "pos": pos, "roles": roles_json, "games": 0 }) }
    let logs: Vec<&Guide> = games.iter().filter_map(|r| ctx.guides.get(&(r.game, r.hero))).collect();
    let n_logs = logs.len() as f64;

    let mut times: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut firsts: Vec<HashMap<i64, i64>> = Vec::new();
    let mut start: IndexMap<Vec<(i64, i64)>, u32> = IndexMap::new();
    let mut early: IndexMap<i64, u32> = IndexMap::new();
    for g in &logs {
        let (mut first, mut pre, mut seen) = (HashMap::new(), IndexMap::<i64, i64>::new(), IndexMap::<i64, ()>::new());
        for (i, t) in &g.buys {
            first.entry(*i).or_insert(*t);
            let Some(it) = c.items.get(i) else { continue };
            if *t <= 0 { *pre.entry(*i).or_default() += 1 }
            else if *t < 600 && !it.full && !it.recipe && it.cost >= 400 { seen.insert(*i, ()); }
        }
        for (i, t) in &first { times.entry(*i).or_default().push(*t) }
        firsts.push(first);
        // Keep whole starting sets that fit the 600 starting gold. The log can record duplicates bought
        // together (two Branches) as one, so sets under 400 gold are treated as incomplete.
        let spent: i64 = pre.iter().map(|(i, q)| c.items[i].cost * q).sum();
        if (400..=600).contains(&spent) {
            let mut set: Vec<_> = pre.into_iter().collect();
            set.sort_unstable();
            *start.entry(set).or_default() += 1;
        }
        for i in seen.into_keys() { *early.entry(i).or_default() += 1 }
    }
    let when = |id: i64| times.get(&id).cloned().and_then(median);

    let slot = (hero, pos);
    let scored: Vec<Scored> = model.base[&slot].iter().map(|(&id, &p)| {
        let mut mult = 1.0;
        let mut why: Vec<(i64, f64)> = enemies.iter().map(|&e| {
            let own = model.own.get(&(slot, e));
            let n = own.map_or(0.0, |o| o.games);
            let seen = own.and_then(|o| o.bought.get(&id)).copied().unwrap_or(0.0);
            let pl = model.pool.get(&(is_core(pos), e)).and_then(|m| m.get(&id)).copied().unwrap_or_default();
            let prior = (pl[0] + POOL_WEIGHT) / (pl[1] + POOL_WEIGHT);
            let f = (seen + OWN_WEIGHT * prior) / (n * p + OWN_WEIGHT);
            mult *= f;
            (e, f)
        }).collect();
        why.sort_by(|a, b| desc(a.1, b.1));
        let rate = 1.0 - ((1.0 - p.min(0.995)).ln() * mult).exp();
        Scored { id, boots: c.items[&id].boots, base: p, rate, time: when(id), why }
    }).collect();

    let min_rate = 4.0 / games.len() as f64;
    let full: Vec<&Scored> = scored.iter().filter(|s| !s.boots && s.id != c.shard && s.base >= min_rate).collect();
    let mut by_rate = full.clone();
    by_rate.sort_by(|a, b| desc(a.rate, b.rate));
    let late = |s: &Scored| s.time.unwrap_or(1_000_000_000);
    let mut core: Vec<&Scored> = by_rate.iter().take(6).copied().collect();
    core.sort_by_key(|s| late(s));
    let chosen: HashSet<i64> = core.iter().map(|s| s.id).collect();
    let (mut situational, mut less) = (Vec::new(), Vec::new());
    if !enemies.is_empty() {
        situational = full.iter().copied().filter(|s| s.rate / s.base >= 1.1 && s.lift() >= 0.01).collect();
        situational.sort_by(|a, b| desc(a.lift(), b.lift()));
        situational.truncate(6);
        less = full.iter().copied().filter(|s| s.rate / s.base <= 0.9 && s.lift() <= -0.02).collect();
        less.sort_by(|a, b| desc(b.lift(), a.lift()));
        less.truncate(4);
    }
    let others: Vec<&Scored> = by_rate.iter().copied().filter(|s| !chosen.contains(&s.id)).take(8).collect();
    let mut boots: Vec<&Scored> = scored.iter().filter(|s| s.boots && s.base >= min_rate).collect();
    boots.sort_by(|a, b| desc(a.rate, b.rate));

    let show = |s: &Scored, time: Option<i64>| {
        let mut v = c.info(s.id);
        v["base"] = json!(s.base);
        v["rate"] = json!(s.rate);
        v["time"] = json!(time);
        v["why"] = s.why.iter().map(|(e, f)| json!({ "enemy": e, "factor": f })).collect();
        v
    };
    let list = |l: &[&Scored]| -> Vec<Value> { l.iter().map(|s| show(s, s.time)).collect() };

    // Swaps: a counter item outside the main build, paired with the main item this lineup weakens most.
    let mut weak: Vec<&Scored> = core.iter().copied().filter(|s| s.lift() <= -0.03).collect();
    weak.sort_by(|a, b| desc(b.lift(), a.lift()));
    let swaps: Vec<Value> = situational.iter().filter(|s| !chosen.contains(&s.id) && s.lift() >= 0.03 && s.rate >= 0.08).take(2).enumerate()
        .map(|(i, s)| json!({ "in": show(s, s.time), "out": weak.get(i).map(|w| show(w, w.time)) })).collect();

    // Median times can mislead when an item is rushed in some games and bought late in others, so swap
    // neighbours when most games with both items bought them the other way round.
    let mut seq: Vec<(&Scored, Option<i64>)> = boots.iter().take(1).chain(core.iter()).map(|s| (*s, s.time)).collect();
    seq.sort_by_key(|s| s.1.unwrap_or(1_000_000_000));
    let pair = |a: i64, b: i64| {
        let both: Vec<(i64, i64)> = firsts.iter().filter_map(|f| Some((*f.get(&a)?, *f.get(&b)?))).collect();
        let first = both.iter().filter(|(x, y)| x <= y).count();
        (both, first)
    };
    for _ in 0..seq.len() {
        for i in 0..seq.len().saturating_sub(1) {
            let (both, first) = pair(seq[i].0.id, seq[i + 1].0.id);
            if both.len() >= 20 && (first as f64) / (both.len() as f64) < 0.45 {
                let (a, b) = (seq[i], seq[i + 1]);
                seq[i] = b;
                seq[i + 1] = (a.0, b.1.max(median(both.iter().map(|x| x.0).collect())));
            }
        }
    }
    let steps: Vec<Value> = seq.iter().map(|(s, t)| show(s, *t)).collect();

    // The most common exact skill order over the first nine non-talent points.
    let is_talent = |a: &i64| c.abilities.get(a).is_some_and(|x| x.talent);
    let mut orders: IndexMap<Vec<i64>, u32> = IndexMap::new();
    for g in &logs {
        let s: Vec<i64> = g.skills.iter().filter(|a| !is_talent(a)).take(9).copied().collect();
        if s.len() == 9 { *orders.entry(s).or_default() += 1 }
    }
    let ability = |id: i64| c.abilities.get(&id).map_or(("", "Unknown"), |a| (&a.key, &a.name));
    let skills = top(&orders).map(|(o, n)| json!({
        "order": o.iter().map(|&a| { let (key, name) = ability(a); json!({ "id": a, "name": name, "key": key }) }).collect::<Vec<_>>(),
        "games": n, "of": logs.len(),
    }));

    // For each tier, count which of the two talents was picked first (late games can take both).
    let slots = c.heroes.iter().find(|h| h.id == hero).map(|h| &h.talents);
    let talents: Vec<Value> = [10, 15, 20, 25].iter().enumerate().filter_map(|(t, level)| {
        let t = t as i64;
        let ids = [*slots?.get(&(t * 2))?, *slots?.get(&(t * 2 + 1))?];
        let mut n = [0u32; 2];
        for g in &logs { if let Some(p) = g.skills.iter().find(|a| ids.contains(a)) { n[(*p == ids[1]) as usize] += 1 } }
        let of = n[0] + n[1];
        if of == 0 { return None }
        let order = if n[1] > n[0] { [1, 0] } else { [0, 1] };
        Some(json!({ "level": level, "of": of, "options": order.map(|k| json!({ "name": ability(ids[k]).1, "rate": n[k] as f64 / of as f64 })) }))
    }).collect();

    let mut early: Vec<(i64, f64, Option<i64>)> = early.iter().map(|(i, n)| (*i, *n as f64 / n_logs, when(*i))).filter(|x| x.1 >= 0.2).collect();
    early.sort_by(|a, b| desc(a.1, b.1));
    early.truncate(6);
    early.sort_by_key(|x| x.2);
    let start = top(&start).map(|(set, _)| json!({
        "items": set.iter().map(|(i, q)| { let mut v = c.info(*i); v["qty"] = json!(q); v }).collect::<Vec<_>>(),
        "left": 600 - set.iter().map(|(i, q)| c.items[i].cost * q).sum::<i64>(),
    }));
    let shard = model.shard.get(&slot).filter(|s| s[1] >= 10.0).map(|s| {
        let mut v = c.info(c.shard);
        v["rate"] = json!(s[0] / s[1]);
        v["time"] = json!(when(c.shard));
        v
    });
    json!({
        "hero": hero, "pos": pos, "roles": roles_json, "games": games.len(), "logged": logs.len(),
        "start": start, "early": early.iter().map(|(i, r, t)| { let mut v = c.info(*i); v["rate"] = json!(r); v["time"] = json!(t); v }).collect::<Vec<_>>(),
        "steps": steps, "swaps": swaps, "situational": list(&situational), "less": list(&less), "others": list(&others),
        "shard": shard, "skills": skills, "talents": talents,
    })
}

/// Winning games of a hero in any role. Every enemy in `must` has to be in the game. Games sharing the most of
/// the lineup come first, newest first among equals. `counts` is how many games would be left with each enemy required.
pub fn recent(c: &Constants, ctx: &Ctx, hero: i64, enemies: &[i64], must: &[i64], limit: usize) -> Value {
    let fits: Vec<&Row> = ctx.rows.iter().filter(|r| r.hero == hero && must.iter().all(|e| r.enemies.contains(e))).collect();
    let counts: Vec<usize> = enemies.iter().map(|e| fits.iter().filter(|r| r.enemies.contains(e)).count()).collect();
    let mut games: Vec<(&Row, Vec<i64>)> = fits.into_iter().map(|r| (r, r.enemies.iter().copied().filter(|e| enemies.contains(e)).collect::<Vec<_>>()))
        .filter(|x| enemies.is_empty() || !x.1.is_empty()).collect();
    games.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(b.0.start.cmp(&a.0.start)));
    json!({ "total": games.len(), "counts": counts, "games": games.iter().take(limit).map(|(r, hit)| json!({
        "match": r.game, "start": r.start, "dur": r.dur, "pos": r.pos, "allies": r.allies, "enemies": r.enemies, "hit": hit,
        "items": r.inv.iter().map(|i| c.info(*i)).collect::<Vec<_>>(),
    })).collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_games_respect_must_haves() {
        let row = |game, hero, enemies: [i64; 5]| Row { game, start: game, dur: 1800, hero, pos: 1, inv: vec![], allies: vec![20, 21, 22, 23], enemies: enemies.to_vec() };
        let rows = vec![row(1, 9, [1, 2, 3, 4, 5]), row(2, 9, [1, 2, 6, 7, 8]), row(3, 9, [1, 6, 7, 8, 10]), row(4, 9, [6, 7, 8, 10, 11]), row(5, 8, [1, 2, 3, 4, 5])];
        let guides = Guides::new();
        let ctx = Ctx { model: Model::build(&rows, &guides, 0), held: HashMap::new(), rows, guides };
        let c = Constants { items: HashMap::new(), abilities: HashMap::new(), heroes: vec![], versions: vec![], shard: 0, artifacts: Default::default() };
        let run = |foes: &[i64], must: &[i64]| {
            let v = recent(&c, &ctx, 9, foes, must, 10);
            (v["games"].as_array().unwrap().iter().map(|g| g["match"].as_i64().unwrap()).collect::<Vec<_>>(), v["counts"].clone())
        };
        assert_eq!(run(&[1, 2, 3], &[]), (vec![1, 2, 3], json!([3, 2, 1])), "closest lineup first");
        assert_eq!(run(&[1, 2, 3], &[2]), (vec![1, 2], json!([2, 2, 1])));
        assert_eq!(run(&[1, 3, 10], &[3, 10]), (vec![], json!([0, 0, 0])));
        assert_eq!(run(&[], &[]).0, vec![4, 3, 2, 1], "newest first without a lineup");
    }
}
