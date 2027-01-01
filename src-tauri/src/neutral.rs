//! Neutral items: which artifact and which enchantment winners take in each tier.
//! Artifacts come from the Immortal wins the app already uses. STRATZ doesn't record enchantments, so those come
//! from winning teams in professional games on OpenDota.
use crate::engine::{Constants, Ctx};
use serde_json::{json, Value};
use std::collections::HashMap;

/// When each tier unlocks, in seconds.
const STARTS: [i64; 5] = [0, 15 * 60, 30 * 60, 50 * 60, 60 * 60];
const WEIGHT: f64 = 20.0;
/// Which hero, item history and income each winner had over the last four weeks.
pub const PRO_QUERY: &str = "select pm.match_id, pm.hero_id, pm.gold_per_min, pm.neutral_item_history from player_matches pm join matches m using(match_id) where m.start_time > extract(epoch from now() - interval '28 days') and pm.neutral_item_history is not null and ((pm.player_slot < 128) = m.radiant_win)";

type Counts = HashMap<i64, f64>;
fn add(m: &mut Counts, id: i64) { *m.entry(id).or_default() += 1.0 }
/// Rates pulled toward a wider group's rates when the sample is small.
fn blend(own: Option<&Counts>, prior: &Counts) -> Counts {
    let n: f64 = own.map_or(0.0, |o| o.values().sum());
    let mut out: Counts = prior.iter().map(|(i, r)| (*i, r * WEIGHT / (n + WEIGHT))).collect();
    for (i, c) in own.into_iter().flatten() { *out.entry(*i).or_default() += c / (n + WEIGHT) }
    out
}
fn rates(c: Option<&Counts>) -> Counts {
    let n: f64 = c.map_or(0.0, |c| c.values().sum());
    c.into_iter().flatten().map(|(i, x)| (*i, x / n)).collect()
}

/// The minutes a player held each artifact, from the inventory at every minute.
pub fn held(report: &Value) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    for id in report.as_array().into_iter().flatten().filter_map(|r| r["neutral0"]["itemId"].as_i64()).filter(|i| *i > 0) {
        match out.iter_mut().find(|h| h.0 == id) { Some(h) => h.1 += 1, None => out.push((id, 1)) }
    }
    out
}

#[derive(Default)]
pub struct Pro { hero: HashMap<(i64, usize), Counts>, group: HashMap<(String, bool, usize), Counts>, pub games: usize }
impl Pro {
    pub fn parse(c: &Constants, v: &Value) -> Option<Self> {
        let ids: HashMap<&str, i64> = c.items.iter().map(|(id, i)| (i.key.as_str(), *id)).collect();
        let mut teams: HashMap<i64, Vec<&Value>> = HashMap::new();
        for r in v["rows"].as_array()? { teams.entry(r["match_id"].as_i64()?).or_default().push(r) }
        let mut pro = Pro { games: teams.len(), ..Default::default() };
        for team in teams.values_mut() {
            // The three highest incomes are the cores.
            team.sort_by_key(|r| -r["gold_per_min"].as_i64().unwrap_or(0));
            for (rank, r) in team.iter().enumerate() {
                let Some(hero) = c.heroes.iter().find(|h| Some(h.id) == r["hero_id"].as_i64()) else { continue };
                let mut last: Option<usize> = None;
                for e in r["neutral_item_history"].as_array().into_iter().flatten() {
                    let time = e["time"].as_i64().unwrap_or(0);
                    let artifact = e["item_neutral"].as_str().and_then(|k| c.artifacts.get(ids.get(k)?)).copied();
                    // Players can keep an old artifact and only take the new tier's enchantment.
                    let next = last.map_or(0, |t| t + 1);
                    let tier = if time >= *STARTS.get(next).unwrap_or(&i64::MAX) { artifact.map_or(next, |a| a.max(next)) } else { continue };
                    if tier >= STARTS.len() || time < STARTS[tier] { continue }
                    last = Some(tier);
                    let Some(id) = e["item_neutral_enhancement"].as_str().and_then(|k| ids.get(k)) else { continue };
                    add(pro.hero.entry((hero.id, tier)).or_default(), *id);
                    add(pro.group.entry((hero.attr.clone(), rank < 3, tier)).or_default(), *id);
                }
            }
        }
        Some(pro)
    }
}

pub fn show(c: &Constants, ctx: &Ctx, pro: Option<&Pro>, hero: i64, pos: i64) -> Value {
    let core = pos <= 3;
    let (mut own, mut any, mut group): (Vec<Counts>, Vec<Counts>, Vec<Counts>) = (vec![Counts::new(); 5], vec![Counts::new(); 5], vec![Counts::new(); 5]);
    for r in &ctx.rows {
        if r.hero != hero && (r.pos <= 3) != core { continue }
        let Some(h) = ctx.held.get(&(r.game, r.hero)) else { continue };
        for tier in 0..5 {
            let Some((id, _)) = h.iter().filter(|(i, _)| c.artifacts.get(i) == Some(&tier)).max_by_key(|x| x.1) else { continue };
            if (r.pos <= 3) == core { add(&mut group[tier], *id) }
            if r.hero == hero { add(&mut any[tier], *id); if r.pos == pos { add(&mut own[tier], *id) } }
        }
    }
    let attr = c.heroes.iter().find(|h| h.id == hero).map(|h| h.attr.clone()).unwrap_or_default();
    let list = |m: Counts, n: usize, min: f64| -> Vec<Value> {
        let mut v: Vec<_> = m.into_iter().filter(|x| x.1 >= min).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        v.into_iter().take(n).map(|(i, r)| { let mut x = c.info(i); x["rate"] = json!(r); x }).collect()
    };
    let total = |m: Option<&Counts>| m.map_or(0.0, |m| m.values().sum::<f64>());
    let tiers: Vec<Value> = (0..5).filter_map(|t| {
        if total(Some(&any[t])) < 10.0 { return None }
        let artifacts = blend(Some(&own[t]), &blend(Some(&any[t]), &rates(Some(&group[t]))));
        let (mine, wide) = pro.map_or((None, None), |p| (p.hero.get(&(hero, t)), p.group.get(&(attr.clone(), core, t))));
        let enchants = if total(wide) >= 20.0 { list(blend(mine, &rates(wide)), 3, 0.08) } else { vec![] };
        Some(json!({ "tier": t + 1, "from": STARTS[t], "games": total(Some(&any[t])), "artifacts": list(artifacts, 5, 0.03), "enchants": enchants, "proGames": total(mine) }))
    }).collect();
    json!(tiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Guides, Model, Row};
    fn constants() -> Constants {
        let item = |id: i64, key: &str| json!({ "id": id, "displayName": key, "shortName": key, "stat": {} });
        Constants::parse(&json!({ "items": [item(1, "aghanims_shard"), item(10, "curio"), item(11, "vest"), item(20, "brick"), item(30, "enhancement_quickened"), item(31, "enhancement_alert")],
            "abilities": [], "gameVersions": [], "heroes": [{ "id": 5, "displayName": "A", "shortName": "a", "stats": { "primaryAttributeEnum": "AGILITY" } }],
            "artifacts": [{ "id": 10, "neutral_item_tier": 0 }, { "id": 11, "neutral_item_tier": 0 }, { "id": 20, "neutral_item_tier": 1 }] })).unwrap()
    }
    #[test]
    fn counts_the_artifact_held_longest_in_each_tier() {
        let slot = |i: i64| json!({ "neutral0": if i > 0 { json!({ "itemId": i }) } else { Value::Null } });
        let h = held(&json!([slot(0), slot(11), slot(10), slot(10), slot(20)]));
        assert_eq!(h, vec![(11, 1), (10, 2), (20, 1)]);
        let c = constants();
        let rows: Vec<Row> = (0..12).map(|g| Row { game: g, start: 0, dur: 2000, hero: 5, pos: 1, inv: vec![], allies: vec![], enemies: vec![] }).collect();
        let guides = Guides::new();
        let ctx = Ctx { model: Model::build(&rows, &guides, 1), held: (0..12).map(|g| ((g, 5), h.clone())).collect(), rows, guides };
        let v = show(&c, &ctx, None, 5, 1);
        assert_eq!((v[0]["tier"].as_i64(), v[0]["artifacts"][0]["key"].as_str(), v[1]["artifacts"][0]["key"].as_str()), (Some(1), Some("curio"), Some("brick")));
        assert_eq!(v[0]["artifacts"].as_array().unwrap().len(), 1);
        assert_eq!(v.as_array().unwrap().len(), 2, "tiers without data are left out");
    }
    #[test]
    fn a_kept_artifact_still_counts_for_the_new_tier() {
        let row = json!({ "match_id": 1, "hero_id": 5, "gold_per_min": 600, "neutral_item_history": [
            { "item_neutral": "curio", "item_neutral_enhancement": "enhancement_quickened", "time": 400 },
            { "item_neutral_enhancement": "enhancement_alert", "time": 1000 } ] });
        let p = Pro::parse(&constants(), &json!({ "rows": [row] })).unwrap();
        assert_eq!(p.hero[&(5, 0)], HashMap::from([(30, 1.0)]));
        assert_eq!(p.hero[&(5, 1)], HashMap::from([(31, 1.0)]));
    }
}
