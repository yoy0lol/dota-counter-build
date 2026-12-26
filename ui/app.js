const { invoke } = window.__TAURI__.core;
const $ = s => document.querySelector(s), CDN = 'https://cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react/';
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const ROLE = ['', 'Carry', 'Mid', 'Offlane', 'Soft support', 'Hard support'];
const tidy = s => esc(String(s).replace(/[+-]?\{[^}]*\}%?\s*/g, '')); // some talent names arrive with an unfilled {value}
const pct = x => Math.round(x * 100) + '%';
const clock = t => t == null ? '' : `${Math.floor(Math.max(t, 0) / 60)}:${String(Math.max(t, 0) % 60).padStart(2, '0')}`;
let heroes = [], byId = new Map(), lastGames = -1, req = 0, syncing = false;
const S = { me: 0, foes: [0, 0, 0, 0, 0], pos: 0, slot: 'me' };
const heroImg = (id, cls = '') => { const h = byId.get(id); return h ? `<img class="${cls}" src="${CDN}heroes/${h.key}.png" alt="${esc(h.name)}" title="${esc(h.name)}">` : ''; };
const itemImg = (i, cls = '') => `<img class="${cls}" src="${CDN}items/${i.key}.png" alt="${esc(i.name)}" title="${esc(i.name)}">`;

const save = () => localStorage.setItem('draft', [S.me, S.pos, ...S.foes].join(','));
function restore() {
  const v = (localStorage.getItem('draft') || '').split(',').map(Number); if (v.length !== 7) return;
  const ok = x => byId.has(x) ? x : 0; S.me = ok(v[0]); S.pos = v[1] >= 1 && v[1] <= 5 ? v[1] : 0; S.foes = v.slice(2).map(ok); advance();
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
  $('#q').value = ''; advance(); draw(); load();
}
async function load() {
  save(); if (!S.me) { $('#out').innerHTML = '<p class="empty">Pick your hero, then add the enemies as they get drafted.</p>'; return; }
  const n = ++req;
  try {
    const r = await invoke('recommend', { hero: S.me, pos: S.pos, enemies: S.foes.filter(Boolean) });
    if (n === req) render(r);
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
  if (!r.games) { $('#out').innerHTML = `<p class="empty">${syncing ? `No ${esc(name)} games stored yet. They're downloading, and this page updates by itself.` : `STRATZ has no high-rank ${esc(name)} games to learn from on this patch, so there's no build to show.`}</p>`; return; }
  const chip = (i, t) => `<div class="chip">${itemImg(i)}${t}</div>`;
  $('#out').innerHTML = `<div class="top"><h2>${esc(name)}, ${ROLE[r.pos].toLowerCase()}</h2><div class="roles">${roles}</div>
    <p class="dim">From ${r.games} high-rank wins this patch.${r.games < 100 ? ' That is a small sample, so treat the numbers as rough.' : ''}</p></div>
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
  ${r.similar.length ? `<div class="block"><h2>Closest real games</h2><p class="dim">Wins against the most of these enemies. Faded heroes aren't in your lineup.</p>${r.similar.map(g => `<div class="game"><a href="https://stratz.com/matches/${g.match}" target="_blank" rel="noopener">${new Date(g.start * 1e3).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}, ${Math.round(g.dur / 60)} min</a><div class="team">${g.enemies.map(e => heroImg(e, g.hit.includes(e) ? 'hit' : '')).join('')}</div><div class="inv">${g.items.map(i => itemImg(i)).join('')}</div></div>`).join('')}</div>` : ''}`;
}
// Fills the draft from the running game. Each hero is applied once per match, so manual changes stick.
function follow(d) {
  if (!d.match || !heroes.length) return;
  let L = {}; try { L = JSON.parse(localStorage.getItem('live')) || {}; } catch {}
  const before = JSON.stringify([S.me, S.foes, L.match]);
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
  draw(); load();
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
function showStatus(s) {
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
  else if (b.dataset.slot) {
    const k = b.dataset.slot === 'me' ? 'me' : +b.dataset.slot;
    if (S.slot === k && k !== 'me' && S.foes[k]) { S.foes[k] = 0; load(); } // second click on a filled enemy slot empties it
    S.slot = k; draw(); $('#q').focus();
  } else if (b.dataset.pos) { S.pos = +b.dataset.pos; load(); }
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
