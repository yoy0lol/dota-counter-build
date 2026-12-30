const { invoke } = window.__TAURI__.core;
const $ = s => document.querySelector(s), CDN = 'https://cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react/';
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const ROLE = ['', 'Carry', 'Mid', 'Offlane', 'Soft support', 'Hard support'];
const tidy = s => esc(String(s).replace(/[+-]?\{[^}]*\}%?\s*/g, '')); // some talent names arrive with an unfilled {value}
const pct = x => Math.round(x * 100) + '%';
const clock = t => t == null ? '' : `${Math.floor(Math.max(t, 0) / 60)}:${String(Math.max(t, 0) % 60).padStart(2, '0')}`;
let heroes = [], byId = new Map(), lastGames = -1, req = 0, syncing = false;
const S = { me: 0, foes: [0, 0, 0, 0, 0], pos: 0, slot: 'me', must: new Set(), show: 6 };
const heroImg = (id, cls = '') => { const h = byId.get(id); return h ? `<img class="${cls}" src="${CDN}heroes/${h.key}.png" alt="${esc(h.name)}" title="${esc(h.name)}">` : ''; };
const itemImg = (i, cls = '') => `<img class="${cls}" src="${CDN}items/${i.key}.png" alt="${esc(i.name)}" title="${esc(i.name)}">`;

const save = () => { localStorage.setItem('draft', [S.me, S.pos, ...S.foes].join(',')); localStorage.setItem('must', [...S.must].join(',')); };
function restore() {
  const v = (localStorage.getItem('draft') || '').split(',').map(Number); if (v.length !== 7) return;
  const ok = x => byId.has(x) ? x : 0; S.me = ok(v[0]); S.pos = v[1] >= 1 && v[1] <= 5 ? v[1] : 0; S.foes = v.slice(2).map(ok); advance();
  S.must = new Set((localStorage.getItem('must') || '').split(',').map(Number).filter(x => S.foes.includes(x) && x));
}
function advance() { const i = S.foes.indexOf(0); S.slot = !S.me ? 'me' : i >= 0 ? i : null; }
function draw() {
  const slot = (k, id) => `<button class="slot ${S.slot === k ? 'on' : ''}" data-slot="${k}" aria-label="${id ? 'Change ' + esc(byId.get(id).name) : k === 'me' ? 'Pick your hero' : 'Pick enemy ' + (k + 1)}">${heroImg(id) || (k === 'me' ? 'Pick' : k + 1)}</button>`;
  $('#me').innerHTML = slot('me', S.me); $('#foes').innerHTML = S.foes.map((id, i) => slot(i, id)).join('');
  const used = new Set([S.me, ...S.foes]), q = $('#q').value.trim().toLowerCase();
  $('#grid').innerHTML = matches(q).map(h => `<button class="hero ${used.has(h.id) ? 'used' : ''}" ${used.has(h.id) ? 'disabled' : ''} data-hero="${h.id}" aria-label="${esc(h.name)}">${heroImg(h.id)}</button>`).join('') || '<p class="dim">No hero by that name.</p>';
}
function matches(q) {
  const plain = s => s.toLowerCase().replace(/[^a-z ]/g, ''); q = plain(q); if (!q) return heroes;
  const rank = h => { const n = plain(h.name), init = n.split(' ').map(w => w[0]).join(''); return n.startsWith(q) ? 0 : init === q ? 0 : n.includes(' ' + q) ? 1 : n.includes(q) ? 2 : 9; };
  return heroes.map(h => [rank(h), h]).filter(x => x[0] < 9).sort((a, b) => a[0] - b[0]).map(x => x[1]);
}
function pick(id) {
  if ([S.me, ...S.foes].includes(id)) return;
  if (S.slot === null) return;
  if (S.slot === 'me') { S.me = id; S.pos = 0; } else S.foes[S.slot] = id;
  $('#q').value = ''; advance(); draw(); load(); if (W.open) showWins(false);
}
async function load() {
  for (const e of S.must) if (!S.foes.includes(e)) S.must.delete(e);
  S.show = 6; save(); if (!S.me) { $('#out').innerHTML = '<p class="empty">Pick your hero, then add the enemies as they get drafted.</p>'; return; }
  const n = ++req;
  try {
    const r = await invoke('recommend', { hero: S.me, pos: S.pos, enemies: S.foes.filter(Boolean) });
    if (n === req) { render(r); await loadRecent(); }
  } catch (e) { if (n === req) $('#out').innerHTML = `<p class="empty">Couldn't work out a build: ${esc(e)}</p>`; }
}
const change = s => { const now = Math.round(s.rate * 100), was = Math.round(s.base * 100), d = now - was; return Math.abs(d) >= 3 ? `<span class="${d > 0 ? 'up' : 'down'}">${d > 0 ? '▲' : '▼'} usually ${was}%</span>` : ''; };
function why(s, up) {
  const w = s.why.filter(x => up ? x.factor > 1.04 : x.factor < 0.96).sort((a, b) => up ? b.factor - a.factor : a.factor - b.factor).slice(0, 3);
  const much = f => { const d = Math.abs(f - 1); return (d >= 0.3 ? 'much ' : d >= 0.12 ? '' : 'slightly ') + (f > 1 ? 'more' : 'less'); };
  return w.map(x => `<span>${heroImg(x.enemy)}${much(x.factor)} vs ${esc(byId.get(x.enemy).name)}</span>`).join('');
}
const rows = (list, up) => list.map(s => `<div class="row">${itemImg(s, 'i')}<b>${esc(s.name)}</b><span>${pct(s.rate)} ${change(s)}</span><div class="why">${why(s, up)}</div></div>`).join('');
function render(r) {
  const name = byId.get(S.me).name, foes = S.foes.filter(Boolean), total = r.roles.reduce((a, x) => a + x.games, 0);
  const roles = r.roles.filter(x => x.games && (x.games / total >= 0.05 || x.pos === r.pos)).map(x => `<button class="${x.pos === r.pos ? 'on' : ''}" aria-pressed="${x.pos === r.pos}" data-pos="${x.pos}">${ROLE[x.pos]} <span class="dim">${x.games}</span></button>`).join('');
  if (!r.games) { $('#out').innerHTML = `<p class="empty">${syncing ? `No ${esc(name)} games stored yet. They're downloading, and this page updates by itself.` : `STRATZ has no Immortal ${esc(name)} wins to learn from on this patch, so there's no build to show.`}</p>`; return; }
  const chip = (i, t) => `<div class="chip">${itemImg(i)}${t}</div>`;
  $('#out').innerHTML = `<div class="top"><h2>${esc(name)}, ${ROLE[r.pos].toLowerCase()}</h2><div class="roles">${roles}<button id="jump">Recent games ↓</button></div>
    <p class="dim">From ${r.games} Immortal wins this patch.${r.games < 100 ? ' That is a small sample, so treat the numbers as rough.' : ''}</p></div>
  <div class="block"><h2>Proposed build order</h2><p class="dim">${foes.length ? 'For this lineup. ' : ''}Buy from top to bottom. The % is how many winning players finish with the item. You only have 6 slots, so sell the early items late in the game.</p>
    <ol class="order">
    ${r.start ? `<li><span class="n">Start</span><div class="chips">${r.start.items.map(i => chip(i, (i.qty > 1 ? i.qty + '× ' : '') + esc(i.name))).join('')}${r.start.left >= 50 ? `<p class="dim left">${r.start.left} gold left for extra Branches or Tangos</p>` : ''}</div></li>` : ''}
    ${r.early.length ? `<li><span class="n">Lane</span><div class="chips">${r.early.map(i => chip(i, esc(i.name))).join('')}</div></li>` : ''}
    ${r.steps.map((s, i) => `<li><span class="n">${i + 1}</span><div class="step">${itemImg(s)}<b>${esc(s.name)}</b><span class="dim">${s.time == null ? '' : 'around ' + clock(s.time)}</span><span class="dim">${s.cost.toLocaleString()} gold</span><span>${pct(s.rate)} ${change(s)}</span></div></li>`).join('')}
    </ol>
    ${r.swaps.length ? `<h3>Swaps for this lineup</h3>${r.swaps.map(w => `<p class="swap">${itemImg(w.in)}<span><b>${esc(w.in.name)}</b>${w.out ? ` in place of ${esc(w.out.name)}` : ' if you have a free slot'}, usually bought around ${clock(w.in.time)}</span></p>`).join('')}` : ''}
    ${r.shard && r.shard.rate >= 0.15 ? `<p class="swap">${itemImg(r.shard)}<span><b>${esc(r.shard.name)}</b> bought by ${pct(r.shard.rate)}, around ${clock(r.shard.time)}</span></p>` : ''}</div>
  ${foes.length ? `<div class="block"><h2>Bought more against these heroes</h2><p class="dim">Good picks for this game. The heroes shown with each item are the reason.</p>${rows(r.situational.filter(s => change(s)), true) || '<p class="dim">Nothing stands out. Follow the usual build.</p>'}</div>
  ${r.less.length ? `<div class="block"><h2>Bought less against these heroes</h2><p class="dim">Weaker than normal here. Some are still worth buying if the percentage is high.</p>${rows(r.less, false)}</div>` : ''}` : ''}
  <div class="block"><h2>Other options</h2><div class="chips">${r.others.map(i => chip(i, pct(i.rate))).join('')}</div></div>
  ${r.skills ? `<div class="block"><h2>Skill order</h2><p class="dim">The most common exact order, used in ${r.skills.games} of ${r.skills.of} games. Talents left out.</p><div class="skills">${r.skills.order.map((a, i) => `<div><img src="${CDN}abilities/${a.key}.png" alt="${esc(a.name)}" title="${esc(a.name)}">${i + 1}</div>`).join('')}</div></div>` : ''}
  ${r.talents.length ? `<div class="block"><h2>Talents</h2><p class="dim">Pick the one in bold. The % is how many winning players chose it over the other.</p>
    <div class="talents">${[...r.talents].reverse().map(t => `<div><span class="n">Level ${t.level}</span><span><b>${tidy(t.options[0].name)}</b> ${pct(t.options[0].rate)}${t.options[0].rate < 0.6 ? ' <span class="dim">(close call)</span>' : ''}${t.of < 30 ? ` <span class="dim">(only ${t.of} games)</span>` : ''}</span><span class="dim">over ${tidy(t.options[1].name)}</span></div>`).join('')}</div></div>` : ''}
<div class="block" id="recent"></div>`;
}
// Fills the draft from the running game. Each hero is applied once per match, so manual changes stick.
function follow(d) {
  if (!d.match || !heroes.length) return;
  if (d.midway) { // an event run has no enemy heroes, so show your event build instead
    const now = `${d.match}/${d.hero}`; if (!d.hero || M.live === now) return;
    M.live = now; M.hero = d.hero; if (!M.open) view('midway'); return;
  }
  let L = {}; try { L = JSON.parse(localStorage.getItem('live')) || {}; } catch {}
  const was = S.me, before = JSON.stringify([S.me, S.foes, L.match]);
  if (L.match !== d.match) { L = { match: d.match, hero: 0, seen: [] }; S.me = 0; S.pos = 0; S.foes = [0, 0, 0, 0, 0]; }
  if (d.hero && d.hero !== L.hero) { L.hero = d.hero; if (S.me !== d.hero) { S.me = d.hero; S.pos = 0; } S.foes = S.foes.map(x => x === d.hero ? 0 : x); }
  for (const e of d.enemies) {
    if (L.seen.includes(e)) continue; L.seen.push(e);
    if (e === S.me || S.foes.includes(e)) continue;
    const i = S.foes.includes(0) ? S.foes.indexOf(0) : S.foes.findIndex(x => !d.enemies.includes(x)); // all five taken: a wrong guess makes room
    if (i >= 0) S.foes[i] = e;
  }
  localStorage.setItem('live', JSON.stringify(L));
  if (JSON.stringify([S.me, S.foes, L.match]) === before) return;
  if (S.slot === null || S.slot === 'me' || S.foes[S.slot] || !S.me) advance();
  draw(); load(); if (W.open && S.me !== was) showWins(false); // your hero just loaded, so show its build
}
let dotaError = '';
function showDota(d) {
  if (d.connected) localStorage.setItem('heard', '1');
  const el = $('#dota'), n = d.enemies.length;
  el.className = d.match ? 'live' : 'dim'; $('#connect').hidden = d.installed;
  const msg = dotaError || (d.error ? `Can't listen for Dota: ${esc(d.error)}` : !d.installed ? 'Load your hero and the enemies from your game by itself. This adds one settings file to your Dota folder.'
    : d.match ? (d.hero ? `Following your game. ${n === 5 ? 'All 5 enemies found.' : `${n} of 5 enemies seen so far. You can add the rest by hand.`}` : 'Following your game. Waiting for your hero.')
    : d.connected ? 'Dota connected. Your next game loads by itself.'
    : localStorage.getItem('heard') ? 'Waiting for Dota to start.'
    : 'One step left: in Steam, right-click Dota 2, open Properties, put <code>-gamestateintegration</code> in Launch Options, then restart Dota.');
  if ($('#dota-msg').dataset.m !== msg) { $('#dota-msg').dataset.m = msg; $('#dota-msg').innerHTML = msg; }
}
// Real Immortal wins of a hero against a lineup. Enemies switched on must be in every game shown.
// Used for the current draft and, under one of the user's own games, for that game's lineup.
const latest = {};
async function showGames(el, { hero, foes, must, show, title }) {
  const n = latest[el.id] = (latest[el.id] || 0) + 1, req = [...must], who = esc(byId.get(hero)?.name ?? 'this hero');
  let r; try { r = await invoke('recent', { hero, enemies: foes, must: req, limit: show }); } catch (e) { console.error(e); return; }
  if (n !== latest[el.id] || !el.isConnected) return;
  const names = req.map(e => esc(byId.get(e).name)), held = el.contains(document.activeElement) && document.activeElement.dataset.must;
  el.innerHTML = `<h2>${title}</h2><p class="dim">Immortal games this patch that ${who} won.${foes.length ? ' Click an enemy to require them in every game. The number is how many games that leaves.' : ' Add enemies to narrow them down.'}</p>
    ${foes.length ? `<div class="must">${foes.map((e, i) => { const on = must.has(e); return `<button data-must="${e}" aria-pressed="${on}" ${!on && !r.counts[i] ? 'disabled' : ''}>${heroImg(e)}<span>${on ? 'Required' : r.counts[i]}</span></button>`; }).join('')}</div>` : ''}
    ${r.total ? `<p class="dim">${r.total.toLocaleString()} ${r.total === 1 ? 'game' : 'games'}${names.length ? ` against ${names.join(' and ')}` : ''}. ${foes.length ? 'Closest lineups first, then newest.' : 'Newest first.'} To watch one, copy its ID and search for it in Dota under Watch. Older replays may be gone.</p>`
      : `<p class="empty">No games against ${names.length ? `${names.join(' and ')} together` : 'any of these heroes'}. ${names.length ? 'Click one again to stop requiring it.' : ''}</p>`}
    ${r.games.map(g => `<div class="game"><div class="when"><a href="https://stratz.com/matches/${g.match}" target="_blank" rel="noopener">${new Date(g.start * 1e3).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}, ${Math.round(g.dur / 60)} min</a><span class="dim">${ROLE[g.pos]}</span></div><div class="teams"><span class="up">Won</span><div class="team">${heroImg(hero, 'hit self')}${g.allies.map(e => heroImg(e, 'hit')).join('')}</div><span class="down">Lost</span><div class="team">${g.enemies.map(e => heroImg(e, g.hit.includes(e) || !foes.length ? 'hit' : '')).join('')}</div></div><div class="inv">${g.items.map(i => itemImg(i)).join('')}</div><button data-copy="${g.match}">Copy ID</button></div>`).join('')}
    ${r.total > r.games.length && show < 200 ? '<button class="more" data-more>Show more</button>' : ''}`;
  if (held) el.querySelector(`[data-must="${held}"]`)?.focus();
}
const loadRecent = () => $('#recent') && showGames($('#recent'), { hero: S.me, foes: S.foes.filter(Boolean), must: S.must, show: S.show, title: 'Recent games' });
const like = { match: 0, hero: 0, foes: [], must: new Set(), show: 6, title: 'Immortal games like this one' }; // the user's game being compared
const loadSimilar = () => $('#similar') && showGames($('#similar'), like);

// Midway of Madness, the co-op event: which heroes, items, skills and teammates win.
const M = { open: false, hero: +localStorage.getItem('midway-hero') || 0, list: null, last: '', at: 0, live: '', req: 0 };
// One page at a time: the build, the user's games, or the event.
function view(page) {
  W.open = page === 'mine'; M.open = page === 'midway';
  $('#mine').hidden = !W.open; $('#out').hidden = W.open || M.open; $('.draft').hidden = M.open; $('#tiers').hidden = $('#event').hidden = !M.open;
  $('#mine-btn').setAttribute('aria-pressed', W.open); $('#midway-btn').setAttribute('aria-pressed', M.open);
  W.last = M.last = ''; tick();
}
const art = i => i.icon ? itemImg({ key: i.icon, name: i.name }) : `<span class="noart" title="${esc(i.name)}">${esc(i.name)}</span>`;
async function loadMidway(e, hasKey) {
  if (!M.open) return;
  const stale = Date.now() - M.at > (e.error ? 60e3 : 600e3), key = JSON.stringify([e.runs, !!e.left, e.error, M.hero, hasKey]); // asking for the list also tops up the runs
  if (M.list && $('#m-left')) $('#m-left').textContent = e.left ? ` Downloading more: ${e.left} calls to go.` : '';
  if (key === M.last && !stale) return; M.last = key; M.at = Date.now();
  if (!hasKey) { $('#tiers').innerHTML = ''; $('#event').innerHTML = '<h2>Midway of Madness</h2><p>These builds come from Valve\'s match feed, which needs your free Steam key, once.</p><button class="more" data-key>Add my Steam key</button>'; return; }
  const n = ++M.req; let list, r;
  try { list = await invoke('midway'); if (list && !list.heroes.some(h => h.id === M.hero)) M.hero = list.heroes[0]?.id ?? 0; r = list && M.hero ? await invoke('midway_hero', { hero: M.hero }) : null; }
  catch (err) { if (n === M.req) $('#event').innerHTML = `<p class="empty">${esc(err)}</p>`; return; }
  if (n !== M.req) return; M.list = list;
  const bad = e.error ? `<p class="down">${esc(e.error)}</p>` : '';
  if (!r) { $('#tiers').innerHTML = ''; $('#event').innerHTML = `<h2>Midway of Madness</h2><p class="empty">Downloading recent runs. The first builds show up in about a minute.</p>${bad}`; return; }
  const held = document.activeElement?.dataset?.event, top = $('#tiers .ranks')?.scrollTop || 0;
  $('#tiers').innerHTML = `<h2>Heroes that win most</h2><p class="dim">Win rate over ${list.runs.toLocaleString()} runs. The average is ${pct(list.rate)}.<span id="m-left"></span></p>${bad}
    <div class="ranks">${list.heroes.map((h, i) => `<button data-event="${h.id}" class="${h.id === M.hero ? 'on' : ''}" aria-pressed="${h.id === M.hero}"><span class="dim">${i + 1}</span>${heroImg(h.id)}<span>${esc(byId.get(h.id)?.name ?? 'Unknown hero')}</span><b class="${h.rate >= list.rate + 0.02 ? 'up' : h.rate <= list.rate - 0.02 ? 'down' : ''}">${pct(h.rate)}</b></button>`).join('')}</div>`;
  $('#tiers .ranks').scrollTop = top; if (held) $(`[data-event="${held}"]`)?.focus();
  if (e.left) $('#m-left').textContent = ` Downloading more: ${e.left} calls to go.`;
  $('#event').innerHTML = eventBuild(r, list);
}
function eventBuild(r, list) {
  const name = esc(byId.get(r.id)?.name ?? 'Unknown hero'), day = t => new Date(t * 1e3).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  const odds = i => { const now = Math.round(i.rate * 100), was = Math.round(r.finalRate * 100); return `<span class="${now > was ? 'up' : now < was ? 'down' : ''}">${now}% win</span>`; };
  const row = (i, n) => `<li><span class="n">${n}</span><div class="step">${art(i)}<b>${esc(i.name)}</b><span class="dim">${i.cost.toLocaleString()} gold</span>${odds(i)}<span class="dim">in ${pct(i.share)} of wins</span>${i.antique && i.parts.length ? `<div class="made dim">Event item. Made from ${i.parts.map(p => `${art(p)}${esc(p.name)}`).join(' + ')}</div>` : ''}</div></li>`;
  const small = i => `<div class="chip wide">${art(i)}${esc(i.name)}<br>${odds(i)}</div>`;
  return `<div class="top"><h2>${name} in Midway of Madness</h2><p>Wins <b>${pct(r.rate)}</b> of runs. The average hero wins ${pct(r.all)}.</p>
    <p class="dim">From ${r.runs.toLocaleString()} runs, ${day(list.from)} to ${day(list.to)}, all difficulties together. Valve's data doesn't include difficulty, souvenirs or augments.${r.finals < 250 ? ' That is a small sample, so treat the numbers as rough.' : ''}</p></div>
  <div class="block"><h2>Winning build</h2><p class="dim">${name} wins ${pct(r.finalRate)} of runs that reach the end. The % on each item is that number for players who had it, compared with players who had about the same gold.</p>
    ${r.build.length ? `<ol class="order">${r.build.map((i, n) => row(i, n + 1)).join('')}</ol><p class="dim">Boots first, then cheapest to most expensive. Purchase times aren't in the data, so buy whichever the shop offers first.</p>` : '<p class="empty">Not enough runs for a build yet.</p>'}</div>
  ${r.backups.length ? `<div class="block"><h2>If the shop doesn't have those</h2><p class="dim">Next best items, strongest first.</p><div class="chips">${r.backups.map(small).join('')}</div></div>` : ''}
  ${r.weak.length ? `<div class="block"><h2>Popular but weaker</h2><p class="dim">Players buy these often, and win less with them than with the same gold spent elsewhere.</p><div class="chips">${r.weak.map(small).join('')}</div></div>` : ''}
  ${r.skills.length ? `<div class="block"><h2>Skill order</h2><p class="dim">The typical order in winning runs. Talents left out.</p><div class="skills">${r.skills.map((a, i) => `<div>${a.icon ? `<img src="${CDN}abilities/${a.icon}.png" alt="${esc(a.name)}" title="${esc(a.name)}">` : `<span class="noart" title="${esc(a.name)}">${esc(a.name)}</span>`}${i + 1}</div>`).join('')}</div></div>` : ''}
  ${r.mates.length ? `<div class="block"><h2>Best teammates</h2><p class="dim">Win rate when ${name} plays with them. Click one to see their build.</p><div class="mates">${r.mates.map(m => `<button data-event="${m.id}">${heroImg(m.id)}<span>${esc(byId.get(m.id)?.name ?? 'Unknown hero')}</span><b>${pct(m.rate)}</b></button>`).join('')}</div></div>` : ''}`;
}

// The user's own games.
const W = { open: false, ranked: localStorage.getItem('wins-ranked') !== '', hero: false, show: 15, req: 0, last: '' };
function showWins(open) { view(open ? 'mine' : ''); }
async function loadWins(m) {
  const key = JSON.stringify([m, S.me, W.ranked, W.hero, W.show]); if (!W.open || key === W.last) return; W.last = key;
  $('#steam').hidden = m.hasKey; $('#wins').hidden = !m.hasKey; if (!m.hasKey) return;
  const n = ++W.req, me = byId.get(S.me), only = W.hero && me;
  let r; try { r = await invoke('my_games', { hero: only ? S.me : 0, ranked: W.ranked, limit: W.show }); } catch (e) { if (n === W.req) $('#wins').innerHTML = `<p class="empty">${esc(e)}</p>`; return; }
  if (n !== W.req) return;
  const held = document.activeElement?.closest?.('#wins') && document.activeElement.id;
  $('#wins').innerHTML = `<div class="top"><h2>My recent games</h2><div class="roles"><button id="w-ranked" class="${W.ranked ? 'on' : ''}" aria-pressed="${W.ranked}">Ranked only</button>${me ? `<button id="w-hero" class="${only ? 'on' : ''}" aria-pressed="${!!only}">${esc(me.name)} only</button>` : ''}</div>
    <p class="record"><b class="up">${r.wins} ${r.wins === 1 ? 'win' : 'wins'}</b>, <b class="down">${r.total - r.wins} ${r.total - r.wins === 1 ? 'loss' : 'losses'}</b> <span class="dim">in ${r.total} ${W.ranked ? 'ranked ' : ''}${r.total === 1 ? 'game' : 'games'}${only ? ` on ${esc(me.name)}` : ''}.${m.left ? ` Loading ${m.left} more.` : ''}</span></p>${m.error ? `<p class="down">${esc(m.error)}</p>` : ''}</div>
    ${r.games.map(g => `<div class="game played ${g.win ? 'won' : 'lost'}"><b class="result">${g.win ? 'Win' : 'Loss'}</b><div class="me">${heroImg(g.hero)}</div><div class="when"><a href="https://stratz.com/matches/${g.match}" target="_blank" rel="noopener">${new Date(g.start * 1e3).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })}</a><span class="dim">${Math.round(g.dur / 60)} min${g.ranked ? '' : ', not ranked'}</span></div><b class="kda" title="Kills / deaths / assists">${g.kda.map(x => x ?? 0).join(' / ')}</b><div class="team">${g.enemies.map(e => heroImg(e, 'hit')).join('')}</div><div class="inv">${g.items.map(i => itemImg(i)).join('')}</div><div class="acts"><button data-like="${g.match}" aria-expanded="${like.match === g.match}">${like.match === g.match ? 'Close' : 'Find similar'}</button><button data-copy="${g.match}">Copy ID</button></div></div>${like.match === g.match ? '<div id="similar"></div>' : ''}`).join('')
      || (m.left ? '' : '<p class="empty">No games here yet.</p>')}
    ${r.total > r.games.length ? '<button id="w-more" class="more">Show more</button>' : ''}`;
  W.games = r.games; loadSimilar();
  if (held) document.getElementById(held)?.focus();
}
function showStatus(s) {
  $('#mine-btn').hidden = s.needsToken || !heroes.length; loadWins(s.mine);
  $('#midway-btn').hidden = $('#mine-btn').hidden; loadMidway(s.event, s.mine.hasKey);
  showDota(s.dota); $('#dota').hidden = s.needsToken || !heroes.length;
  syncing = s.syncing;
  $('#setup').hidden = !s.needsToken; $('main').hidden = s.needsToken || !heroes.length;
  const el = $('#status'), when = s.updated && new Date(s.updated).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  el.className = s.error ? 'bad' : '';
  el.textContent = s.needsToken ? '' : s.error ? `Download stopped: ${s.error}` : s.syncing ? `Downloading patch ${s.patch} games: ${s.done} of ${s.total} heroes` : !s.ready ? 'Loading…' : `Patch ${s.patch}, ${s.matches.toLocaleString()} matches${when ? ', updated ' + when : ''}`;
  $('#update').hidden = !s.update; $('#update').textContent = `Restart to update to ${s.update}`;
  $('#version').textContent = `Version ${s.version}.`;
  if (lastGames >= 0 && s.games !== lastGames && S.me) load(); lastGames = s.games;
}
document.addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.hero) pick(+b.dataset.hero);
  else if (b.dataset.event) { M.hero = +b.dataset.event; localStorage.setItem('midway-hero', M.hero); if (b.closest('.mates')) scrollTo({ top: 0, behavior: 'smooth' }); tick(); }
  else if ('key' in b.dataset) showWins(true);
  else if (b.id === 'midway-btn') view(M.open ? '' : 'midway');
  else if (b.dataset.slot) {
    const k = b.dataset.slot === 'me' ? 'me' : +b.dataset.slot;
    if (S.slot === k && k !== 'me' && S.foes[k]) { S.foes[k] = 0; load(); } // second click on a filled enemy slot empties it
    S.slot = k; draw(); $('#q').focus();
  } else if (b.dataset.pos) { S.pos = +b.dataset.pos; load(); }
  else if (b.dataset.must) {
    const e = +b.dataset.must, mine = b.closest('#similar'), q = mine ? like : S;
    q.must.has(e) ? q.must.delete(e) : q.must.add(e); q.show = 6;
    if (mine) loadSimilar(); else { save(); loadRecent(); }
  } else if (b.dataset.like) {
    const g = W.games.find(g => g.match === +b.dataset.like), open = like.match !== g.match;
    Object.assign(like, { match: open ? g.match : 0, hero: g.hero, foes: g.enemies, must: new Set(), show: 6 });
    W.last = ''; tick().then(() => $(`[data-like="${g.match}"]`)?.focus());
  }
  else if (b.dataset.copy) navigator.clipboard.writeText(b.dataset.copy).then(() => { b.textContent = 'Copied'; }, () => { b.textContent = b.dataset.copy; });
  else if (b.id === 'mine-btn') showWins(!W.open);
  else if (b.id === 'w-ranked') { W.ranked = !W.ranked; localStorage.setItem('wins-ranked', W.ranked ? '1' : ''); W.show = 15; tick(); }
  else if (b.id === 'w-hero') { W.hero = !W.hero; W.show = 15; tick(); }
  else if (b.id === 'w-more') { W.show += 15; tick(); }
  else if ('more' in b.dataset) { if (b.closest('#similar')) { like.show += 12; loadSimilar(); } else { S.show += 12; loadRecent(); } }
  else if (b.id === 'jump') $('#recent').scrollIntoView({ behavior: 'smooth' });
  else if (b.id === 'clear') { S.foes = [0, 0, 0, 0, 0]; advance(); draw(); load(); }
});
$('#q').addEventListener('input', draw);
$('#q').addEventListener('keydown', e => { if (e.key === 'Enter') { const used = [S.me, ...S.foes], h = matches(e.target.value).find(h => !used.includes(h.id)); if (h && e.target.value.trim()) pick(h.id); } });
$('#setup').addEventListener('submit', async e => {
  e.preventDefault(); const b = $('#setup button'), msg = $('#setup-msg');
  b.disabled = true; msg.className = 'dim'; msg.textContent = 'Checking…';
  try { await invoke('set_token', { token: $('#token').value }); $('#token').value = ''; msg.textContent = ''; await tick(); }
  catch (err) { msg.className = 'down'; msg.textContent = err; }
  b.disabled = false;
});
$('#steam').addEventListener('submit', async e => {
  e.preventDefault(); const b = $('#steam button'), msg = $('#steam-msg');
  b.disabled = true; msg.className = 'dim'; msg.textContent = 'Checking…';
  try { await invoke('set_steam_key', { key: $('#steam-key').value }); $('#steam-key').value = ''; msg.textContent = ''; await tick(); }
  catch (err) { msg.className = 'down'; msg.textContent = err; }
  b.disabled = false;
});
function pin(on) {
  localStorage.setItem('pin', on ? '1' : ''); $('#pin').setAttribute('aria-pressed', on);
  $('#pin').textContent = on ? 'On top: on' : 'On top: off'; invoke('set_on_top', { on });
}
$('#pin').addEventListener('click', () => pin(!localStorage.getItem('pin')));
$('#connect').addEventListener('click', async () => {
  try { await invoke('connect_dota'); dotaError = ''; } catch (e) { dotaError = esc(e); }
  await tick();
});
$('#update').addEventListener('click', () => { $('#update').disabled = true; invoke('install_update').catch(() => { $('#update').disabled = false; }); });
async function tick() {
  const s = await invoke('status');
  if (s.ready && !heroes.length) { heroes = await invoke('heroes'); byId = new Map(heroes.map(h => [h.id, h])); restore(); draw(); load(); }
  follow(s.dota); showStatus(s); return s;
}
pin(!!localStorage.getItem('pin'));
(async function poll() { let s; try { s = await tick(); } catch (e) { console.error(e); } setTimeout(poll, s?.ready ? 3000 : 400); })();
