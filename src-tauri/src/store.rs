//! Local match database.
use crate::engine::{Constants, Ctx, Guide, Guides, Model, Row};
use rusqlite::{params, Connection, Result};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, path::Path};

pub fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("pragma journal_mode=wal;
        create table if not exists matches(id integer primary key, start int, dur int, ver int, rank int, bracket int, players text);
        create table if not exists guides(match_id int, hero int, buys text, skills text, primary key(match_id,hero));
        create table if not exists synced(hero int primary key, at int);
        create table if not exists neutral(match_id int, hero int, held text, primary key(match_id,hero));")?;
    // Games stored before neutral items were collected have to be fetched once more.
    if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 1 { db.execute_batch("begin; delete from synced; pragma user_version=1; commit;")? }
    Ok(db)
}

/// STRATZ rank bracket of a match, by average rank. Immortal games only: nearly every player in them is
/// Immortal, while games averaging Divine are around half Immortal.
const IMMORTAL: i64 = 8;

/// Use the newest patch on its own. Right after a patch lands there are too few games, so step back
/// one patch at a time until there are enough, and say so in the label.
pub fn choose_patch(db: &Connection, c: &Constants) -> Result<(HashSet<i64>, String)> {
    let count: HashMap<i64, i64> = db.prepare("select ver, count(*) from matches where bracket = ? group by ver")?.query_map([IMMORTAL], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    let (mut used, mut n) = (Vec::new(), 0);
    for v in c.versions.iter().take(4) {
        if n >= 5000 { break }
        n += count.get(&v.0).unwrap_or(&0);
        used.push(v);
    }
    let have: Vec<&str> = used.iter().filter(|v| count.contains_key(&v.0)).map(|v| v.1.as_str()).collect();
    let label = match have.as_slice() {
        [] => used.first().map(|v| v.1.clone()).unwrap_or_default(),
        [one] => one.to_string(),
        [new, .., old] => format!("{old} to {new}"),
    };
    Ok((used.iter().map(|v| v.0).collect(), label))
}

pub fn load(db: &Connection, c: &Constants, versions: &HashSet<i64>) -> Result<Ctx> {
    let mut rows = Vec::new();
    let mut q = db.prepare("select id, start, dur, ver, players from matches where bracket = ? order by id")?;
    let mut it = q.query([IMMORTAL])?;
    while let Some(m) = it.next()? {
        let (game, start, dur, ver): (i64, i64, i64, i64) = (m.get(0)?, m.get(1)?, m.get(2)?, m.get(3)?);
        if !versions.contains(&ver) || dur < 1200 { continue }
        let text: String = m.get(4)?;
        let Ok(ps) = serde_json::from_str::<Vec<(i64, i64, i64, i64, Vec<i64>)>>(&text) else { continue };
        for (hero, radiant, win, pos, inv) in &ps {
            if *win == 0 || *pos == 0 { continue }
            rows.push(Row { game, start, dur, hero: *hero, pos: *pos,
                inv: inv.iter().copied().filter(|i| c.items.get(i).is_some_and(|x| x.full)).collect(),
                allies: ps.iter().filter(|p| p.1 == *radiant && p.0 != *hero).map(|p| p.0).collect(),
                enemies: ps.iter().filter(|p| p.1 != *radiant).map(|p| p.0).collect() });
        }
    }
    let mut guides = Guides::new();
    let mut q = db.prepare("select match_id, hero, buys, skills from guides")?;
    let mut it = q.query([])?;
    while let Some(g) = it.next()? {
        let (buys, skills): (String, String) = (g.get(2)?, g.get(3)?);
        guides.insert((g.get(0)?, g.get(1)?), Guide { buys: serde_json::from_str(&buys).unwrap_or_default(), skills: serde_json::from_str(&skills).unwrap_or_default() });
    }
    let model = Model::build(&rows, &guides, c.shard);
    let mut held = HashMap::new();
    let mut q = db.prepare("select match_id, hero, held from neutral")?;
    let mut it = q.query([])?;
    while let Some(n) = it.next()? { held.insert((n.get(0)?, n.get(1)?), serde_json::from_str(&n.get::<_, String>(2)?).unwrap_or_default()); }
    Ok(Ctx { held, rows, guides, model })
}

pub fn page_query(hero: i64, skip: i64) -> String {
    format!("{{heroStats{{guide(heroId:{hero},take:1){{matchCount guides(skip:{skip},take:100){{matchId
      matchPlayer{{stats{{itemPurchases{{time itemId}} inventoryReport{{neutral0{{itemId}}}}}} abilities{{abilityId time}}}}
      match{{averageRank bracket startDateTime durationSeconds gameVersionId players{{heroId isRadiant isVictory position
        item0Id item1Id item2Id item3Id item4Id item5Id backpack0Id backpack1Id backpack2Id}}}}}}}}}}}}")
}

pub fn save_page(db: &mut Connection, hero: i64, guides: &[Value]) -> Result<()> {
    let tx = db.transaction()?;
    for g in guides {
        let (Some(id), m) = (g["matchId"].as_i64(), &g["match"]) else { continue };
        let Some(ps) = m["players"].as_array().filter(|p| p.len() == 10) else { continue };
        let players: Vec<Value> = ps.iter().map(|p| {
            let mut inv: Vec<i64> = Vec::new();
            for k in ["item0Id", "item1Id", "item2Id", "item3Id", "item4Id", "item5Id", "backpack0Id", "backpack1Id", "backpack2Id"] {
                if let Some(i) = p[k].as_i64().filter(|i| *i > 0) { if !inv.contains(&i) { inv.push(i) } }
            }
            let flag = |k: &str| p[k].as_bool().unwrap_or(false) as i64;
            let pos = p["position"].as_str().and_then(|s| s.strip_prefix("POSITION_")).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            json!([p["heroId"].as_i64().unwrap_or(0), flag("isRadiant"), flag("isVictory"), pos, inv])
        }).collect();
        let n = |k: &str| m[k].as_i64();
        tx.execute("insert or ignore into matches values(?,?,?,?,?,?,?)", params![id, n("startDateTime").unwrap_or(0), n("durationSeconds").unwrap_or(0),
            n("gameVersionId").unwrap_or(0), n("averageRank"), n("bracket"), json!(players).to_string()])?;
        let p = &g["matchPlayer"];
        let buys: Vec<Value> = p["stats"]["itemPurchases"].as_array().into_iter().flatten().map(|b| json!([b["itemId"], b["time"]])).collect();
        let mut learned: Vec<&Value> = p["abilities"].as_array().into_iter().flatten().collect();
        learned.sort_by_key(|a| a["time"].as_i64());
        let skills: Vec<&Value> = learned.iter().map(|a| &a["abilityId"]).collect();
        tx.execute("insert or ignore into guides values(?,?,?,?)", params![id, hero, json!(buys).to_string(), json!(skills).to_string()])?;
        let held = crate::neutral::held(&p["stats"]["inventoryReport"]);
        if !held.is_empty() { tx.execute("insert or ignore into neutral values(?,?,?)", params![id, hero, json!(held).to_string()])?; }
    }
    tx.commit()
}

pub fn mark_synced(db: &Connection, hero: i64, at: i64) -> Result<usize> { db.execute("insert or replace into synced values(?,?)", [hero, at]) }
pub fn synced(db: &Connection) -> Result<HashMap<i64, i64>> { db.prepare("select hero, at from synced")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect() }
