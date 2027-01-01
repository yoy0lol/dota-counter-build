//! The user's own matches, straight from Valve's Dota API, which lists games STRATZ doesn't have.
//! The key is only ever sent to api.steampowered.com, and errors never quote the address because it contains the key.
use crate::engine::Constants;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusqlite::{params, Connection, Result as Sql};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::HashSet, time::Duration};
use tokio::{sync::Mutex, time::{sleep, sleep_until, Instant}};

const RANKED: i64 = 7;
const GAP: Duration = Duration::from_millis(1600); // Valve asks for about one call a second and refuses some even then

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View { pub has_key: bool, pub stored: usize, pub left: usize, pub error: Option<String> }

pub fn valid_key(k: &str) -> bool { k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit()) }

/// A STRATZ token names the Steam account it belongs to, so the user doesn't have to enter an ID.
pub fn account(token: &str) -> Option<i64> {
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?.trim_end_matches('=')).ok()?).ok()?;
    let id = &claims["SteamId"];
    id.as_i64().or_else(|| id.as_str()?.parse().ok()).filter(|i| *i > 0)
}

pub struct Valve { http: reqwest::Client, next: Mutex<Instant> }
impl Valve {
    pub fn new() -> Self { Self { http: reqwest::Client::builder().timeout(Duration::from_secs(30)).build().expect("HTTP client"), next: Mutex::new(Instant::now()) } }
    async fn get(&self, key: &str, method: &str, args: &str) -> Result<Value, String> {
        let mut problem = String::new();
        for wait in [4, 10, 20, 0] {
            // One queue for everything that uses the key.
            let at = { let mut n = self.next.lock().await; let at = (*n).max(Instant::now()); *n = at + GAP; at };
            sleep_until(at).await;
            match self.http.get(format!("https://api.steampowered.com/IDOTA2Match_570/{method}/v1/?key={key}&{args}")).send().await {
                Err(_) => problem = "Couldn't reach Valve. Check your internet connection.".into(),
                Ok(r) => match r.status().as_u16() {
                    200 => match r.json::<Value>().await { Ok(mut v) => return Ok(v["result"].take()), Err(_) => problem = "Valve sent an unreadable answer.".into() },
                    401 | 403 => return Err("Valve didn't accept that key.".into()),
                    429 => problem = "Valve is limiting requests. Trying again in a few minutes.".into(),
                    c => problem = format!("Valve's match service has a problem (HTTP {c}). Trying again in a few minutes."),
                },
            }
            sleep(Duration::from_secs(wait)).await;
        }
        Err(problem)
    }
    /// (match ID, sequence number) of the account's last 100 games, newest first.
    pub async fn history(&self, key: &str, account: i64) -> Result<Vec<(i64, i64)>, String> {
        let r = self.get(key, "GetMatchHistory", &format!("account_id={account}&matches_requested=100")).await?;
        if r["status"].as_i64() != Some(1) { return Err("Valve isn't sharing your matches. In Dota's settings, turn on Expose Public Match Data.".into()) }
        Ok(r["matches"].as_array().into_iter().flatten().filter_map(|m| Some((m["match_id"].as_i64()?, m["match_seq_num"].as_i64()?))).collect())
    }
    /// The sequence number of the newest match anywhere.
    pub async fn newest(&self, key: &str) -> Result<i64, String> {
        self.get(key, "GetMatchHistory", "matches_requested=1").await?["matches"][0]["match_seq_num"].as_i64().ok_or_else(|| "Valve's match list is empty right now.".into())
    }
    /// 100 matches of every kind, starting at a sequence number.
    pub async fn feed(&self, key: &str, seq: i64) -> Result<Vec<Value>, String> {
        let mut r = self.get(key, "GetMatchHistoryBySequenceNum", &format!("start_at_match_seq_num={seq}&matches_requested=100")).await?;
        Ok(match r["matches"].take() { Value::Array(m) => m, _ => vec![] })
    }
    pub async fn details(&self, key: &str, id: i64, seq: i64) -> Result<Option<Value>, String> {
        let mut r = self.get(key, "GetMatchHistoryBySequenceNum", &format!("start_at_match_seq_num={seq}&matches_requested=1")).await?;
        Ok(r["matches"].as_array_mut().and_then(|m| m.iter_mut().find(|m| m["match_id"].as_i64() == Some(id)).map(Value::take)))
    }
}

pub fn create(db: &Connection) -> Sql<()> { db.execute_batch("create table if not exists mine(id int, account int, start int, lobby int, hero int, win int, game text, primary key(id, account));") }
pub fn known(db: &Connection, account: i64) -> Sql<HashSet<i64>> { db.prepare("select id from mine where account = ?")?.query_map([account], |r| r.get(0))?.collect() }

/// Keeps what the page needs of one match. False when the match has no usable result for this account.
pub fn save(db: &Connection, account: i64, m: &Value) -> Sql<bool> {
    let Some(ps) = m["players"].as_array() else { return Ok(false) };
    let radiant = |p: &Value| p["player_slot"].as_i64().unwrap_or(0) < 128;
    let (Some(me), Some(id), Some(radiant_win)) = (ps.iter().find(|p| p["account_id"].as_i64() == Some(account)), m["match_id"].as_i64(), m["radiant_win"].as_bool()) else { return Ok(false) };
    let items: Vec<i64> = (0..6).filter_map(|i| me[format!("item_{i}")].as_i64()).filter(|i| *i > 0).collect();
    let enemies: Vec<i64> = ps.iter().filter(|p| radiant(p) != radiant(me)).filter_map(|p| p["hero_id"].as_i64()).filter(|h| *h > 0).collect();
    let game = json!({ "match": id, "start": m["start_time"], "dur": m["duration"], "hero": me["hero_id"], "kda": [me["kills"], me["deaths"], me["assists"]], "items": items, "enemies": enemies });
    db.execute("insert or replace into mine values(?,?,?,?,?,?,?)", params![id, account, m["start_time"].as_i64(), m["lobby_type"].as_i64(), me["hero_id"].as_i64(), radiant(me) == radiant_win, game.to_string()])?;
    Ok(true)
}

/// Newest first. `hero` 0 means any hero.
pub fn games(db: &Connection, c: &Constants, account: i64, hero: i64, ranked: bool, limit: i64) -> Sql<Value> {
    let filter = "from mine where account = ?1 and (?2 = 0 or hero = ?2) and (?3 = 0 or lobby = ?4)";
    let (total, wins): (i64, i64) = db.query_row(&format!("select count(*), coalesce(sum(win), 0) {filter}"), params![account, hero, ranked, RANKED], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let games = db.prepare(&format!("select game, lobby, win {filter} order by start desc limit ?5"))?
        .query_map(params![account, hero, ranked, RANKED, limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, bool>(2)?)))?.collect::<Sql<Vec<_>>>()?;
    let games: Vec<Value> = games.iter().filter_map(|(g, lobby, win)| {
        let mut g: Value = serde_json::from_str(g).ok()?;
        g["win"] = json!(win);
        g["ranked"] = json!(*lobby == Some(RANKED));
        g["items"] = g["items"].as_array()?.iter().filter_map(|i| i.as_i64()).filter(|i| c.items.contains_key(i)).map(|i| c.info(i)).collect();
        Some(g)
    }).collect();
    Ok(json!({ "total": total, "wins": wins, "games": games }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_account_in_a_token() {
        let t = |claims: &str| format!("x.{}.y", URL_SAFE_NO_PAD.encode(claims));
        assert_eq!(account(&t(r#"{"SteamId":"42"}"#)), Some(42));
        assert_eq!(account(&t(r#"{"SteamId":42}"#)), Some(42));
        assert_eq!(account(&t("{}")), None);
        assert_eq!(account("nope"), None);
    }
    #[test]
    fn lists_my_games_with_results() {
        let db = Connection::open_in_memory().unwrap();
        create(&db).unwrap();
        let game = |id: i64, slot: i64, radiant_win: bool, lobby: i64| json!({ "match_id": id, "start_time": id, "duration": 1800, "lobby_type": lobby, "radiant_win": radiant_win,
            "players": [{ "account_id": 42, "player_slot": slot, "hero_id": 8, "kills": 1, "deaths": 2, "assists": 3, "item_0": 0 }, { "account_id": 7, "player_slot": 128 - slot, "hero_id": 9 }] });
        for g in [game(1, 0, true, 7), game(2, 128, true, 7), game(3, 128, false, 7), game(4, 0, true, 12)] { assert!(save(&db, 42, &g).unwrap()) }
        assert!(!save(&db, 99, &game(5, 0, true, 7)).unwrap());
        let c = Constants { items: Default::default(), abilities: Default::default(), heroes: vec![], versions: vec![], shard: 0, artifacts: Default::default() };
        let ids = |hero, ranked| games(&db, &c, 42, hero, ranked, 10).unwrap()["games"].as_array().unwrap().iter().map(|g| (g["match"].as_i64().unwrap(), g["win"].as_bool().unwrap())).collect::<Vec<_>>();
        assert_eq!((ids(0, false), ids(0, true), ids(9, false)), (vec![(4, true), (3, true), (2, false), (1, true)], vec![(3, true), (2, false), (1, true)], vec![]));
        let all = games(&db, &c, 42, 0, false, 1).unwrap();
        assert_eq!((all["total"].as_i64(), all["wins"].as_i64()), (Some(4), Some(3)));
        assert_eq!(known(&db, 42).unwrap().len(), 4);
    }
}
