pub mod engine;
pub mod event;
mod gsi;
mod mine;
pub mod neutral;
pub mod store;
mod stratz;

use engine::{Constants, Ctx};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::VecDeque, fs, path::PathBuf, sync::{Arc, Mutex, RwLock}, time::{Duration, SystemTime, UNIX_EPOCH}};
use stratz::{Client, Error};
use tauri::{async_runtime::spawn, AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_updater::{Update, UpdaterExt};

const DAY: i64 = 86_400_000;
fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    needs_token: bool, ready: bool, syncing: bool, done: usize, total: usize, matches: usize, games: usize,
    error: Option<String>, patch: String, updated: Option<i64>, update: Option<String>, version: String, dota: gsi::View, mine: mine::View, event: EventStatus,
}
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventStatus { runs: usize, left: usize, error: Option<String> }
struct Core {
    dir: PathBuf,
    api: Client,
    db: Mutex<Connection>,
    token: Mutex<Option<String>>,
    status: Mutex<Status>,
    data: RwLock<Option<(Arc<Constants>, Arc<Ctx>)>>,
    pro: RwLock<Option<Arc<neutral::Pro>>>,
    queue: Mutex<VecDeque<i64>>,
    running: tokio::sync::Mutex<()>,
    update: Mutex<Option<(Update, Vec<u8>)>>,
    game: Mutex<gsi::Game>,
    valve: mine::Valve,
    steam_key: Mutex<Option<String>>,
    reading: tokio::sync::Mutex<()>,
    event: RwLock<Option<Arc<event::Model>>>,
    sampling: tokio::sync::Mutex<()>,
}
/// Lets the listener thread hold just the game part of the shared state.
struct GameRef(Arc<Core>);
impl std::ops::Deref for GameRef { type Target = Mutex<gsi::Game>; fn deref(&self) -> &Self::Target { &self.0.game } }
type App<'a> = State<'a, Arc<Core>>;

impl Core {
    fn status<R>(&self, f: impl FnOnce(&mut Status) -> R) -> R { f(&mut self.status.lock().unwrap()) }
    fn token(&self) -> Option<String> { self.token.lock().unwrap().clone() }

    /// Hero, item and patch lists. Cached for a day; an older copy is used when STRATZ is unreachable.
    async fn constants(&self, token: &str) -> Result<Constants, Error> {
        let file = self.dir.join("constants-2.json");
        let cached = || fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| Constants::parse(&v));
        let fresh = fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_millis() < DAY as u128);
        if fresh { if let Some(c) = cached() { return Ok(c) } }
        let fetch = async {
            let mut a = self.api.query(token, "{constants{items{id displayName shortName stat{cost isRecipe neutralItemTier}} heroes{id displayName shortName talents{abilityId slot} stats{primaryAttributeEnum}} gameVersions{id name}}}").await?;
            let mut b = self.api.query(token, "{constants{abilities{id name isTalent language{displayName}}}}").await?;
            let mut v = a["constants"].take();
            v["abilities"] = b["constants"]["abilities"].take();
            // STRATZ no longer fills in neutral tiers. Without Valve's list the app only loses that section.
            if let Some(mut list) = self.api.public("https://www.dota2.com/datafeed/itemlist", &[("language", "english")]).await {
                let all = list["result"]["data"]["itemabilities"].take();
                v["artifacts"] = all.as_array().into_iter().flatten().filter(|i| i["neutral_item_tier"].as_i64().is_some_and(|t| t >= 0)).cloned().collect();
            }
            Ok(v)
        };
        match fetch.await {
            Ok(v) => {
                let c = Constants::parse(&v).ok_or_else(|| Error::Other("STRATZ changed its data format. The app needs an update.".into()))?;
                let _ = fs::write(&file, v.to_string());
                Ok(c)
            }
            Err(Error::BadToken) => Err(Error::BadToken),
            Err(e) => cached().ok_or(e),
        }
    }

    /// Enchantments from professional games. Refreshed daily; an older copy is used when OpenDota is unreachable.
    async fn sync_pro(&self, c: &Constants) {
        let file = self.dir.join("pro-neutral.json");
        let cached = || fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| neutral::Pro::parse(c, &v));
        let fresh = fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_millis() < DAY as u128);
        let mut pro = if fresh { cached() } else { None };
        if pro.is_none() {
            let v = self.api.public("https://api.opendota.com/api/explorer", &[("sql", neutral::PRO_QUERY)]).await;
            pro = v.as_ref().and_then(|v| neutral::Pro::parse(c, v)).filter(|p| p.games > 0);
            match (&pro, v) { (Some(_), Some(v)) => { let _ = fs::write(&file, v.to_string()); } _ => pro = cached() }
        }
        if pro.is_some() { *self.pro.write().unwrap() = pro.map(Arc::new) }
    }

    fn rebuild(&self, c: &Arc<Constants>) -> Result<(), Error> {
        let fail = |e: rusqlite::Error| Error::Other(format!("Database problem: {e}"));
        let (ctx, patch, updated) = {
            let db = self.db.lock().unwrap();
            let (versions, patch) = store::choose_patch(&db, c).map_err(fail)?;
            (store::load(&db, c, &versions).map_err(fail)?, patch, store::synced(&db).map_err(fail)?.into_values().max())
        };
        let matches = ctx.rows.iter().map(|r| r.game).collect::<std::collections::HashSet<_>>().len();
        let games = ctx.rows.len();
        *self.data.write().unwrap() = Some((c.clone(), Arc::new(ctx)));
        self.status(|s| { s.ready = true; s.matches = matches; s.games = games; s.patch = patch; s.updated = updated });
        Ok(())
    }

    async fn sync_hero(&self, token: &str, hero: i64) -> Result<(), Error> {
        let fail = |e: rusqlite::Error| Error::Other(format!("Database problem: {e}"));
        let (mut skip, mut total) = (0, 1);
        while skip < total && skip < 1000 {
            let d = self.api.query(token, &store::page_query(hero, skip)).await?;
            let g = &d["heroStats"]["guide"][0];
            let Some(page) = g["guides"].as_array().filter(|p| !p.is_empty()) else { break };
            total = g["matchCount"].as_i64().unwrap_or(0);
            store::save_page(&mut self.db.lock().unwrap(), hero, page).map_err(fail)?;
            skip += 100;
        }
        store::mark_synced(&self.db.lock().unwrap(), hero, now()).map_err(fail)?;
        Ok(())
    }

    fn account(&self) -> Option<i64> { mine::account(&self.token()?) }

    /// Fetches the user's own matches that aren't stored yet, newest first.
    async fn sync_mine(&self) {
        let Ok(_one) = self.reading.try_lock() else { return };
        let (key, account) = (self.steam_key.lock().unwrap().clone(), self.account());
        let (Some(key), Some(account)) = (key, account) else { return };
        let fail = |e: rusqlite::Error| format!("Database problem: {e}");
        let run = async {
            let seen = mine::known(&self.db.lock().unwrap(), account).map_err(fail)?;
            self.status(|s| s.mine.stored = seen.len());
            let new: Vec<_> = self.valve.history(&key, account).await?.into_iter().filter(|m| !seen.contains(&m.0)).collect();
            for (i, (id, seq)) in new.iter().enumerate() {
                self.status(|s| s.mine.left = new.len() - i);
                let Some(m) = self.valve.details(&key, *id, *seq).await? else { continue };
                if mine::save(&self.db.lock().unwrap(), account, &m).map_err(fail)? { self.status(|s| s.mine.stored += 1) }
            }
            Ok::<_, String>(())
        };
        let r = run.await;
        self.status(|s| { s.mine.left = 0; s.mine.error = r.err() });
    }

    fn rebuild_event(&self) -> Result<(), String> {
        let runs = event::load(&self.db.lock().unwrap()).map_err(|e| format!("Database problem: {e}"))?;
        self.status(|s| s.event.runs = runs.len());
        *self.event.write().unwrap() = (!runs.is_empty()).then(|| Arc::new(event::Model::build(&runs)));
        Ok(())
    }

    /// Tops up the event runs. Only used once someone opens that page, since it is a few hundred calls the first time.
    async fn sync_event(&self) {
        let Ok(_one) = self.sampling.try_lock() else { return };
        let Some(key) = self.steam_key.lock().unwrap().clone() else { return };
        let fail = |e: rusqlite::Error| format!("Database problem: {e}");
        let run = async {
            self.rebuild_event()?;
            let newest = self.valve.newest(&key).await?;
            let todo = event::missing(&self.db.lock().unwrap(), newest).map_err(fail)?;
            for (i, slot) in todo.iter().enumerate() {
                self.status(|s| s.event.left = todo.len() - i);
                let matches = self.valve.feed(&key, slot * event::STEP).await?;
                event::save(&mut self.db.lock().unwrap(), *slot, &matches).map_err(fail)?;
                if i % 15 == 14 { self.rebuild_event()? }
            }
            self.rebuild_event()
        };
        let r = run.await;
        self.status(|s| { s.event.left = 0; s.event.error = r.err() });
    }

    async fn worker(&self, token: &str, c: &Arc<Constants>) -> Result<(), Error> {
        loop {
            let Some(hero) = self.queue.lock().unwrap().pop_front() else { return Ok(()) };
            self.sync_hero(token, hero).await?;
            if self.status(|s| { s.done += 1; s.done % 16 == 0 }) { self.rebuild(c)? }
        }
    }

    async fn sync(&self) {
        let Ok(_one) = self.running.try_lock() else { return };
        let Some(token) = self.token() else { return self.status(|s| s.needs_token = true) };
        let run = async {
            let c = Arc::new(self.constants(&token).await?);
            self.sync_pro(&c).await;
            self.rebuild(&c)?;
            let seen = store::synced(&self.db.lock().unwrap()).map_err(|e| Error::Other(e.to_string()))?;
            let due: VecDeque<i64> = c.heroes.iter().map(|h| h.id).filter(|h| now() - seen.get(h).unwrap_or(&0) > DAY).collect();
            if due.is_empty() { return Ok(()) }
            self.status(|s| { s.syncing = true; s.done = 0; s.total = due.len() });
            *self.queue.lock().unwrap() = due;
            // Three at a time to hide network latency; the client still paces the total call rate.
            let r = tokio::try_join!(self.worker(&token, &c), self.worker(&token, &c), self.worker(&token, &c));
            self.rebuild(&c)?;
            r.map(|_| ())
        };
        let r = run.await;
        self.queue.lock().unwrap().clear();
        self.status(|s| {
            s.syncing = false;
            s.error = r.as_ref().err().map(|e| e.to_string());
            if matches!(r, Err(Error::BadToken)) { s.needs_token = true }
        });
    }
}

#[tauri::command]
fn status(app: App) -> Status {
    let mut s = app.status(|s| s.clone());
    let data = app.data.read().unwrap();
    let id = |key: &str| data.as_ref()?.0.heroes.iter().find(|h| h.key == key).map(|h| h.id);
    s.dota = gsi::View { installed: s.dota.installed, error: s.dota.error, ..app.game.lock().unwrap().view(id) };
    s
}

#[tauri::command]
fn connect_dota(app: App) -> Result<(), String> { gsi::install()?; app.status(|s| s.dota.installed = true); Ok(()) }

#[tauri::command]
fn heroes(app: App) -> Vec<Value> {
    let data = app.data.read().unwrap();
    let mut h: Vec<_> = data.iter().flat_map(|d| &d.0.heroes).collect();
    h.sort_by(|a, b| a.name.cmp(&b.name));
    h.iter().map(|h| json!({ "id": h.id, "name": h.name, "key": h.key })).collect()
}

#[tauri::command(async)]
fn recommend(app: App, hero: i64, pos: i64, enemies: Vec<i64>) -> Result<Value, String> {
    let (c, ctx) = app.data.read().unwrap().clone().ok_or("Still loading")?;
    let known = |id: i64| c.heroes.iter().any(|h| h.id == id);
    if !known(hero) || !(0..=5).contains(&pos) { return Err("Unknown hero or role".into()) }
    let mut foes: Vec<i64> = Vec::new();
    for e in enemies { if known(e) && e != hero && !foes.contains(&e) && foes.len() < 5 { foes.push(e) } }
    let mut q = app.queue.lock().unwrap();
    if let Some(i) = q.iter().position(|h| *h == hero) { q.remove(i); q.push_front(hero) }
    drop(q);
    let mut v = engine::recommend(&c, &ctx, hero, pos, &foes);
    let pro = app.pro.read().unwrap().clone();
    v["neutral"] = neutral::show(&c, &ctx, pro.as_deref(), hero, v["pos"].as_i64().unwrap_or(1));
    Ok(v)
}

#[tauri::command(async)]
fn recent(app: App, hero: i64, enemies: Vec<i64>, must: Vec<i64>, limit: usize) -> Result<Value, String> {
    let (c, ctx) = app.data.read().unwrap().clone().ok_or("Still loading")?;
    Ok(engine::recent(&c, &ctx, hero, &enemies, &must, limit.min(200)))
}

#[tauri::command]
fn midway(app: App) -> Value {
    let core = app.inner().clone();
    spawn(async move { core.sync_event().await });
    app.event.read().unwrap().as_ref().map_or(Value::Null, |m| m.list())
}

#[tauri::command]
fn midway_item(id: i64) -> Value { event::item(id) }
#[tauri::command]
fn midway_perks() -> Value { event::tree() }

/// Souvenirs and augments, which only midwaystats publishes. Refreshed twice a day; an older copy is used when it's unreachable.
#[tauri::command]
async fn midway_extras(app: App<'_>, hero: i64) -> Result<Value, String> {
    let file = app.dir.join(format!("midwaystats-{hero}.json"));
    let cached = || fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| event::extras(&v));
    let fresh = fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_millis() < DAY as u128 / 2);
    if fresh { if let Some(v) = cached() { return Ok(v) } }
    let got = app.api.public(&format!("https://midwaystats.com/data/heroes/{hero}.json"), &[]).await;
    if let Some((raw, v)) = got.and_then(|v| event::extras(&v).map(|e| (v, e))) { let _ = fs::write(&file, raw.to_string()); return Ok(v) }
    cached().ok_or_else(|| "Couldn't reach midwaystats.com, which has the souvenir and augment results.".into())
}

#[tauri::command(async)]
fn midway_hero(app: App, hero: i64) -> Value { app.event.read().unwrap().as_ref().map_or(Value::Null, |m| m.hero(hero)) }

#[tauri::command(async)]
fn my_games(app: App, hero: i64, ranked: bool, limit: i64) -> Result<Value, String> {
    let (c, _) = app.data.read().unwrap().clone().ok_or("Still loading")?;
    let account = app.account().ok_or("Couldn't tell which Steam account is yours from the STRATZ token.")?;
    let db = app.db.lock().unwrap();
    mine::games(&db, &c, account, hero, ranked, limit.clamp(1, 500)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_steam_key(app: App<'_>, key: String) -> Result<(), String> {
    let key = key.trim().to_string();
    if !mine::valid_key(&key) { return Err("That doesn't look like a Steam key. It's 32 letters and numbers.".into()) }
    let account = app.account().ok_or("Couldn't tell which Steam account is yours from the STRATZ token.")?;
    app.valve.history(&key, account).await?;
    fs::write(app.dir.join("steam-key.txt"), &key).map_err(|e| format!("Couldn't save the key: {e}"))?;
    *app.steam_key.lock().unwrap() = Some(key);
    app.status(|s| s.mine = mine::View { has_key: true, stored: s.mine.stored, ..Default::default() });
    let core = app.inner().clone();
    spawn(async move { core.sync_mine().await });
    Ok(())
}

#[tauri::command]
async fn set_token(app: App<'_>, token: String) -> Result<(), String> {
    let token = token.trim().to_string();
    if token.is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) { return Err("That doesn't look like a token. Copy the whole thing and try again.".into()) }
    app.api.query(&token, "{constants{gameVersions{id}}}").await.map_err(|e| e.to_string())?;
    fs::write(app.dir.join("token.txt"), &token).map_err(|e| format!("Couldn't save the token: {e}"))?;
    *app.token.lock().unwrap() = Some(token);
    app.status(|s| { s.needs_token = false; s.error = None });
    let core = app.inner().clone();
    spawn(async move { core.sync().await });
    Ok(())
}

#[tauri::command]
fn set_on_top(window: WebviewWindow, on: bool) -> Result<(), String> { window.set_always_on_top(on).map_err(|e| e.to_string()) }

#[tauri::command]
fn install_update(app: App) -> Result<(), String> {
    let Some((update, bytes)) = app.update.lock().unwrap().take() else { return Ok(()) };
    update.install(bytes).map_err(|e| e.to_string()) // on Windows this closes the app and reopens the new version
}

/// Downloads a new version if there is one. At launch it installs straight away; later it waits for a
/// click so it never closes the app mid-draft. Each version is auto-installed once at most, so a
/// failing installer can't cause a restart loop.
async fn check_update(handle: &AppHandle, core: &Core, at_launch: bool) {
    if core.update.lock().unwrap().is_some() { return }
    let Ok(updater) = handle.updater() else { return };
    let Ok(Some(update)) = updater.check().await else { return };
    let Ok(bytes) = update.download(|_, _| {}, || {}).await else { return };
    let (version, tried) = (update.version.clone(), core.dir.join("last-update.txt"));
    if at_launch && fs::read_to_string(&tried).unwrap_or_default() != version && fs::write(&tried, &version).is_ok() && update.install(&bytes).is_ok() { return }
    *core.update.lock().unwrap() = Some((update, bytes));
    core.status(|s| s.update = Some(version));
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") { let _ = w.unminimize(); let _ = w.set_focus(); }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // Both variables are for development and testing.
            let dir = std::env::var_os("COUNTER_BUILD_DIR").map(PathBuf::from).map_or_else(|| app.path().app_local_data_dir(), Ok)?;
            fs::create_dir_all(&dir)?;
            let token = std::env::var("STRATZ_TOKEN").ok().or_else(|| fs::read_to_string(dir.join("token.txt")).ok()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
            let steam_key = std::env::var("STEAM_API_KEY").ok().or_else(|| fs::read_to_string(dir.join("steam-key.txt")).ok()).map(|k| k.trim().to_string()).filter(|k| mine::valid_key(k));
            let db = store::open(&dir.join("matches.db"))?;
            mine::create(&db)?;
            event::create(&db)?;
            let core = Arc::new(Core {
                api: Client::new(), db: Mutex::new(db), dir, valve: mine::Valve::new(), reading: tokio::sync::Mutex::new(()), event: RwLock::new(None), sampling: tokio::sync::Mutex::new(()),
                status: Mutex::new(Status { needs_token: token.is_none(), version: app.package_info().version.to_string(), mine: mine::View { has_key: steam_key.is_some(), ..Default::default() }, ..Default::default() }),
                steam_key: Mutex::new(steam_key),
                token: Mutex::new(token), data: RwLock::new(None), pro: RwLock::new(None), queue: Mutex::default(), running: tokio::sync::Mutex::new(()), update: Mutex::new(None), game: Mutex::default(),
            });
            let listening = gsi::listen(GameRef(core.clone()));
            core.status(|s| s.dota = gsi::View { installed: gsi::installed(), error: listening.err().map(|e| e.to_string()), ..Default::default() });
            app.manage(core.clone());
            let m = core.clone();
            spawn(async move { loop { m.sync_mine().await; tokio::time::sleep(Duration::from_secs(180)).await } });
            let (c, handle) = (core.clone(), app.handle().clone());
            spawn(async move { loop { c.sync().await; tokio::time::sleep(Duration::from_secs(3600)).await } });
            spawn(async move {
                let mut at_launch = true;
                loop { check_update(&handle, &core, at_launch).await; at_launch = false; tokio::time::sleep(Duration::from_secs(4 * 3600)).await }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![status, heroes, recommend, recent, my_games, midway, midway_hero, midway_item, midway_perks, midway_extras, set_steam_key, set_token, set_on_top, install_update, connect_dota])
        .run(tauri::generate_context!())
        .expect("failed to start the app");
}
