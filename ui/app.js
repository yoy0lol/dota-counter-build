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
// What each enchantment gives. The size grows with the tier.
const ENCHANT = { quickened: 'move speed, mana', vital: 'health and mana regen', brawny: 'health, health regen', tough: 'damage, armor', alert: 'attack speed, attack range', mystical: 'mana regen, magic resist', crude: 'faster attacks, less intelligence', nimble: 'move speed %, damage', keen_eyed: 'cast range, mana regen, less max mana', titanic: 'base damage, status resist', greedy: 'gold per minute, mana, less damage', timeless: 'spell damage, longer debuffs', evolved: 'main attribute, stronger artifact', fleetfooted: 'big move speed', vampiric: 'lifesteal, spell lifesteal', hulking: 'max health, regen, slower attacks', audacious: 'attack speed, magic damage, you take more damage', feverish: 'shorter cooldowns, less max mana', manic: 'faster attacks and casts, less vision' };
function neutrals(tiers) {
  if (!tiers?.length) return syncing ? '<div class="block"><h2>Neutral items</h2><p class="dim">Downloading. This fills in by itself.</p></div>' : '';
  const pick = (i, k, note) => `<div class="pick ${k ? '' : 'best'}">${itemImg(i)}<span><b>${esc(i.name)}</b> ${pct(i.rate)}${note ? `<br><span class="dim">${note}</span>` : ''}</span></div>`;
  return `<div class="block"><h2>Neutral items</h2><p class="dim">The game offers you a few at random, so take the one closest to the top. The % is how many winners picked it. Artifacts are from Immortal wins. Enchantments are from pro wins in the last 4 weeks, on this hero and similar ones.</p>
    <div class="tiers">${tiers.map(t => `<div class="tier"><h3>Tier ${t.tier} <span class="dim">${t.from ? `from ${clock(t.from)}` : 'from the start'}${t.games < 40 ? `, only ${t.games} games` : ''}</span></h3><div class="two"><div><p class="dim">Artifact</p>${t.artifacts.map((i, k) => pick(i, k)).join('')}</div><div><p class="dim">Enchantment</p>${t.enchants.map((i, k) => pick(i, k, ENCHANT[i.key.replace('enhancement_', '')])).join('') || '<p class="dim">Not enough games.</p>'}</div></div></div>`).join('')}</div></div>`;
}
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
  ${neutrals(r.neutral)}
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
const M = { extra: {}, points: Math.min(80, Math.max(1, +localStorage.getItem('midway-points') || 10)), luck: localStorage.getItem('midway-luck') === '1', node: '', done: new Set((localStorage.getItem('midway-done') || '').split(',').map(Number).filter(Boolean)), open: false, hero: +localStorage.getItem('midway-hero') || 0, list: null, last: '', at: 0, live: '', req: 0 };
// One page at a time: the build, the user's games, or the event.
function view(page) {
  closeItem();
  W.open = page === 'mine'; M.open = page === 'midway';
  $('#mine').hidden = !W.open; $('#out').hidden = W.open || M.open; $('.draft').hidden = M.open; $('#tiers').hidden = $('#event').hidden = !M.open;
  $('#mine-btn').setAttribute('aria-pressed', W.open); $('#midway-btn').setAttribute('aria-pressed', M.open);
  W.last = M.last = ''; tick();
}
const art = i => i.icon ? itemImg({ key: i.icon, name: i.name }) : `<span class="noart" title="${esc(i.name)}">${esc(i.name)}</span>`;
// Any event item can be clicked for its breakdown.
const pressable = (i, inner, cls = 'it') => `<button class="${cls}" data-item="${i.id}" title="What's in ${esc(i.name)}?">${inner}</button>`;
const D = { back: [], from: null };
async function openItem(id, fresh) {
  const i = await invoke('midway_item', { id }); if (!i) return;
  if (fresh) { D.back = []; D.from = document.activeElement?.dataset?.item ?? null; } D.id = id;
  const gold = n => n.toLocaleString() + ' gold';
  const branch = p => `<li>${pressable(p, `${art(p)}<span>${esc(p.name)}</span><span class="dim">${gold(p.cost)}</span>`)}${inside(p)}</li>`;
  const inside = p => p.parts?.length ? `<ul>${p.parts.map(branch).join('')}${p.recipe ? `<li><div class="scroll"><img src="${CDN}items/recipe.png" alt=""><span>Recipe</span><span class="dim">${gold(p.recipe)}</span></div></li>` : ''}</ul>` : '';
  const el = $('#detail');
  el.innerHTML = `${D.back.length ? '<button class="back" data-back>Back</button>' : ''}<div class="head">${art(i)}<div><h2 id="detail-name">${esc(i.name)}</h2><p class="dim">${gold(i.cost)}${i.antique ? ', only in this event' : ''}</p></div><button data-close>Close</button></div>
    <h3>Made from</h3>${i.parts.length ? `<div class="tree">${inside(i).replace('<ul>', '<ul style="margin:0;padding:0;border:0">')}</div>` : '<p class="dim">Nothing. You buy it whole.</p>'}
    ${i.attrs.length ? `<h3>Stats</h3><ul>${i.attrs.map(a => `<li>${esc(a)}</li>`).join('')}</ul>` : ''}
    ${i.text.map(([t, s]) => `${t ? `<h3>${esc(t)}</h3>` : '<h3>What it does</h3>'}${s.split('\n').map(l => `<p>${esc(l)}</p>`).join('')}`).join('')}
    ${i.cd || i.mp ? `<p class="dim">${[i.cd && `Cooldown ${esc(i.cd)}s`, i.mp && `${esc(i.mp)} mana`].filter(Boolean).join(', ')}</p>` : ''}
    ${i.into.length ? `<h3>Builds into</h3><ul class="tree">${i.into.map(branch).join('')}</ul>` : ''}`;
  el.hidden = false; el.scrollTop = 0; el.querySelector('[data-close]').focus();
}
function closeItem() { if ($('#detail').hidden) return; $('#detail').hidden = true; if (D.from) $(`#event [data-item="${D.from}"]`)?.focus(); }
document.addEventListener('keydown', e => { if (e.key === 'Escape') closeItem(); });
document.addEventListener('pointerdown', e => { if (!e.target.closest('#detail,[data-item]')) closeItem(); });

function perkPlan() {
  const o = M.perks[M.luck ? 'luck' : 'best'], own = new Set(), at = Array(8).fill(0), spent = Array(8).fill(0); let left = M.points, next = null;
  for (const [p, i] of o) { // in order; whatever is left over goes to the next cheaper perk that can be reached
    if (i !== at[p]) continue;
    const c = M.tree[p].nodes[i].cost;
    if (c <= left) { left -= c; own.add(p + '.' + i); at[p]++; spent[p] += c; } else next ??= [p, i];
  }
  return { own, at, spent, left, next: next && next.join('.') };
}
function drawPerks() {
  const el = $('#perks'); if (!el || !M.tree) return;
  const { own, at, spent, left, next } = perkPlan(), [np, ni] = (next ?? '').split('.').map(Number), [sp, si] = (M.node || next || '0.0').split('.').map(Number), s = M.tree[sp].nodes[si];
  const lead = M.tree.map((t, p) => [t.name, spent[p], at[p]]).filter(x => x[1]).sort((a, b) => b[1] - a[1]);
  const held = document.activeElement?.closest?.('#perks') && document.activeElement;
  const sel = held && (held.id ? '#' + held.id : held.dataset.node ? `[data-node="${held.dataset.node}"]` : held.dataset.step ? `[data-step="${held.dataset.step}"]` : null);
  if (held?.id !== 'points') $('#points').value = M.points;
  $('#p-steady').className = M.luck ? '' : 'on'; $('#p-steady').setAttribute('aria-pressed', !M.luck); $('#p-luck').className = M.luck ? 'on' : ''; $('#p-luck').setAttribute('aria-pressed', M.luck);
  $('#p-body').innerHTML = `<p><b>${lead.length ? lead.map(x => `${x[1]} in ${x[0]}`).join(', ') : 'Nothing yet'}</b>${left ? ` <span class="dim">(${left} left over)</span>` : ''}</p>
    <div class="paths">${M.tree.map((t, p) => `<div class="path"><span>${esc(t.name)}</span><b class="${spent[p] ? '' : 'zero'}">${spent[p]} pts</b><div class="nodes">${t.nodes.map((n, i) => { const k = p + '.' + i; return `<button data-node="${k}" class="${own.has(k) ? 'on' : ''}${k === next ? ' next' : ''}${k === M.node ? ' sel' : ''}" title="${esc(n.name)}: ${esc(n.text)}" aria-label="${esc(`${t.name} ${i + 1}, ${n.name}, costs ${n.cost}${own.has(k) ? ', take it' : ''}`)}">${n.cost}</button>`; }).join('')}</div></div>`).join('')}</div>
    <p style="margin-top:10px"><b>${esc(s.name)}</b> (${esc(M.tree[sp].name)}, ${s.cost} ${s.cost === 1 ? 'point' : 'points'}): ${esc(s.text)}${!M.node && next ? ` <span class="dim">This is the next one to save for.</span>` : ''}</p>`;
  if (sel && sel !== '#points') el.querySelector(sel)?.focus();
}
function setPoints(n) { M.points = Math.min(80, Math.max(1, Math.round(n) || 1)); M.node = ''; localStorage.setItem('midway-points', M.points); drawPerks(); }

async function loadExtras(id) {
  const known = M.extra[id];
  if (!known || (known.err && Date.now() - known.at > 60e3)) {
    M.extra[id] = { at: Date.now() };
    try { M.extra[id] = { at: Date.now(), v: await invoke('midway_extras', { hero: id }) }; } catch (e) { M.extra[id] = { at: Date.now(), err: String(e) }; }
  }
  if (M.hero === id) drawExtras();
}
const eventIcon = i => !i ? '<span class="noicon"></span>' : `<img src="${i.startsWith('event/') ? i + '.webp' : CDN + i + '.png'}" alt="">`;
function drawExtras() {
  const el = $('#extras'), x = M.extra[M.hero]; if (!el) return;
  if (!x?.v) { el.innerHTML = `<div class="block"><h2>Best souvenirs and augments</h2><p class="${x?.err ? 'down' : 'dim'}">${x?.err ? esc(x.err) : 'Loading…'}</p></div>`; return; }
  const r = x.v, name = esc(byId.get(M.hero)?.name ?? 'this hero');
  const odds = (v, was) => { const a = Math.round(v * 100), b = Math.round(was * 100); return `<b class="${a > b ? 'up' : a < b ? 'down' : ''}">${a}% win</b>`; };
  const souv = (s, i) => `<div><span class="n">${i + 1}</span>${eventIcon(s.icon)}<div><b>${esc(s.name)}</b><p>${esc(s.text)}</p></div>${odds(s.rate, r.souvenirRate)}<span class="dim">${s.games.toLocaleString()} runs${s.games < 150 ? ', rough' : ''}</span></div>`;
  const popular = [...r.souvenirs].sort((a, b) => b.games - a.games).slice(0, 4).filter(s => s.rate < r.souvenirRate - 0.01);
  const chips = l => `<div class="chips small">${l.map(s => `<div class="chip wide" title="${esc(s.text)}">${eventIcon(s.icon)}${esc(s.name)}<br>${pct(s.rate)} win</div>`).join('')}</div>`;
  const aug = a => `<div>${eventIcon(a.icon)}<div><b>${esc(a.name)}</b><p>${a.gives?.length ? esc(a.gives.join(', ')) + '.' : ''}${a.needs ? ` Only with the ${esc(a.needs)} souvenir.` : ''}</p></div>${odds(a.rate, r.augmentRate)}<span class="dim">in ${pct(a.share)} of runs</span></div>`;
  const common = r.augments.filter(a => a.share >= 0.25).slice(0, 5), rare = r.augments.filter(a => a.share < 0.25 && a.share >= 0.04 && a.rate > r.augmentRate).slice(0, 5);
  el.innerHTML = `<div class="block"><h2>Best starting souvenirs</h2><p class="dim">${name} wins ${pct(r.souvenirRate)} of runs that last 30 minutes. The % is that number with each souvenir, from ${r.souvenirRuns.toLocaleString()} runs.</p>
    <div class="found souv">${r.souvenirs.slice(0, 5).map(souv).join('') || '<p class="empty">Not enough runs yet.</p>'}</div>
    ${popular.length ? `<h3>Popular but weaker</h3>${chips(popular)}` : ''}
    ${r.later.length ? `<h3>If you're offered another one later</h3>${chips(r.later.slice(0, 5))}` : ''}</div>
  <div class="block"><h2>Best augments</h2><p class="dim">The usual is ${pct(r.augmentRate)}. Numbers like 1 / 2 / 3 / 4 are what the augment gives at each level.</p>
    <h3>You'll see these often</h3><div class="found">${common.map(aug).join('')}</div>
    ${rare.length ? `<h3>Rarer, grab them when they show up</h3><div class="found">${rare.map(aug).join('')}</div><p class="dim">Rare ones look a little better than they are, because long, rich runs see more of them.</p>` : ''}
    <p class="dim" style="margin-top:8px">Souvenir and augment results are from <a href="https://midwaystats.com" target="_blank" rel="noopener">midwaystats.com</a>${r.updated ? `, updated ${new Date(r.updated).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}` : ''}.</p></div>`;
}
function roundsBlock(r) {
  const t = r.rounds; if (!t) return '';
  const day = t => new Date(t * 1e3).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  return `<div class="block"><h2>Best items each round</h2><p class="dim">What to buy in the shop before each round, best first, compared with players who had similar gold. The % is how many winners bought it there, so low numbers are normal: the shop is random. It's a small edge, about 3 more wins per 100 runs. From ${t.runs.toLocaleString()} ${esc(byId.get(r.id)?.name ?? '')} runs, ${day(t.from) === day(t.to) ? 'all from ' + day(t.to) : `${day(t.from)} to ${day(t.to)}`}${t.runs < 100 ? '. That is a small sample, so treat it as rough' : ''}.</p>
    <div class="shops">${t.shops.map(s => `<div class="shop"><div><b>Before ${esc(s.name)}</b><p class="dim">About ${Math.round(s.gold / 100) * 100 >= 1000 ? (s.gold / 1000).toFixed(1) + 'k' : Math.round(s.gold / 10) * 10} gold earned so far${s.max < 10000 ? `. Shop sells up to ${s.max.toLocaleString()}` : ''}</p></div>
      <div class="chips">${s.items.map((i, n) => pressable(i, `${art(i)}${esc(i.name)}<br>${pct(i.share)}`, `chip wide${n ? '' : ' best'}`)).join('') || '<span class="dim">Too few runs to pick a favorite here.</span>'}</div></div>`).join('')}</div></div>`;
}
const doneBox = id => `<label class="done"><input type="checkbox" id="done" ${M.done.has(id) ? 'checked' : ''}>I've completed a run with this hero</label>`;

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
  M.tree ??= await invoke('midway_perks'); M.perks = r.perks; if (n !== M.req) return;
  const held = document.activeElement?.dataset?.event, inside = document.activeElement?.closest?.('#event') && document.activeElement, keep = inside && (inside.id ? '#' + inside.id : inside.dataset.node ? `[data-node="${inside.dataset.node}"]` : inside.dataset.item ? `[data-item="${inside.dataset.item}"]` : ''), top = $('#tiers .ranks')?.scrollTop || 0;
  $('#tiers').innerHTML = `<h2>Heroes that win most</h2><p class="dim">Win rate over ${list.runs.toLocaleString()} runs. The average is ${pct(list.rate)}.<span id="m-left"></span></p><p class="dim" id="m-done"></p>${bad}
    <div class="ranks">${list.heroes.map((h, i) => `<button data-event="${h.id}" class="${h.id === M.hero ? 'on' : ''}" aria-pressed="${h.id === M.hero}"><span class="dim">${i + 1}</span>${heroImg(h.id)}<span>${esc(byId.get(h.id)?.name ?? 'Unknown hero')}</span><span class="tick" data-tick="${h.id}"></span><b class="${h.rate >= list.rate + 0.02 ? 'up' : h.rate <= list.rate - 0.02 ? 'down' : ''}">${pct(h.rate)}</b></button>`).join('')}</div>`;
  $('#tiers .ranks').scrollTop = top; if (held) $(`[data-event="${held}"]`)?.focus();
  if (e.left) $('#m-left').textContent = ` Downloading more: ${e.left} calls to go.`;
  $('#event').innerHTML = eventBuild(r, list); drawDone(); drawPerks(); drawExtras(); loadExtras(M.hero); if (keep) $('#event').querySelector(keep)?.focus();
}
function drawDone() {
  const ids = [...document.querySelectorAll('[data-tick]')]; for (const t of ids) { const on = M.done.has(+t.dataset.tick); t.textContent = on ? '✓' : ''; t.title = on ? 'Completed' : ''; }
  $('#m-done').textContent = `You've completed a run with ${ids.filter(t => M.done.has(+t.dataset.tick)).length} of ${ids.length} heroes.`;
}
function eventBuild(r, list) {
  const name = esc(byId.get(r.id)?.name ?? 'Unknown hero'), day = t => new Date(t * 1e3).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  const odds = i => { const now = Math.round(i.rate * 100), was = Math.round(r.finalRate * 100); return `<span class="${now > was ? 'up' : now < was ? 'down' : ''}">${now}% win</span>`; };
  const row = (i, n) => `<li><span class="n">${n}</span><div class="step">${pressable(i, `${art(i)}<span>${esc(i.name)}</span>`)}<span class="dim">${i.cost.toLocaleString()} gold</span>${odds(i)}<span class="dim">in ${pct(i.share)} of wins</span>${i.antique && i.parts.length ? `<div class="made dim">Event item. Made from ${i.parts.map(p => pressable(p, `${art(p)}${esc(p.name)}`)).join(' + ')}</div>` : ''}</div></li>`;
  const small = i => pressable(i, `${art(i)}${esc(i.name)}<br>${odds(i)}`, 'chip wide');
  return `<div class="top"><h2>${name} in Midway of Madness</h2><p>Wins <b>${pct(r.rate)}</b> of runs. The average hero wins ${pct(r.all)}.</p>
    <p class="dim">From ${r.runs.toLocaleString()} runs, ${day(list.from)} to ${day(list.to)}, all difficulties together.${r.finals < 250 ? ' That is a small sample, so treat the numbers as rough.' : ''}</p>${doneBox(r.id)}</div>
  <div class="block"><h2>Winning build</h2><p class="dim">${name} wins ${pct(r.finalRate)} of runs that reach the end. The % on each item is that number for players who had it, compared with players who had about the same gold. Click any item to see what it's made of.</p>
    ${r.build.length ? `<ol class="order">${r.build.map((i, n) => row(i, n + 1)).join('')}</ol><p class="dim">Boots first, then cheapest to most expensive. Buy whichever the shop offers first.</p>` : '<p class="empty">Not enough runs for a build yet.</p>'}</div>
  ${r.backups.length ? `<div class="block"><h2>If the shop doesn't have those</h2><p class="dim">Next best items, strongest first.</p><div class="chips">${r.backups.map(small).join('')}</div></div>` : ''}
  ${r.weak.length ? `<div class="block"><h2>Popular but weaker</h2><p class="dim">Players buy these often, and win less with them than with the same gold spent elsewhere.</p><div class="chips">${r.weak.map(small).join('')}</div></div>` : ''}
  ${roundsBlock(r)}
  <div class="block" id="perks"><h2>Perks</h2><p class="dim">Type how many points you have and take the green ones. No public data records perks, so this is a guide worked out from what each perk does and whether ${name} wins with attacks or spells, not from win rates.</p>
    <div class="points"><button data-step="-1" aria-label="One point less">−</button><input id="points" type="number" inputmode="numeric" min="1" max="80" aria-label="Perk points" value="${M.points}"><button data-step="1" aria-label="One point more">+</button><span>points</span><div class="roles"><button id="p-steady">Steady</button><button id="p-luck">Luck and shop</button></div></div><div id="p-body"></div></div>
  <div id="extras"></div>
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
document.addEventListener('input', e => { if (e.target.id === 'points' && e.target.value) setPoints(+e.target.value); });
document.addEventListener('change', e => {
  if (e.target.id === 'points') e.target.value = M.points;
  if (e.target.id === 'done') { e.target.checked ? M.done.add(M.hero) : M.done.delete(M.hero); localStorage.setItem('midway-done', [...M.done].join(',')); drawDone(); }
});
document.addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.hero) pick(+b.dataset.hero);
  else if (b.dataset.item) { const inside = b.closest('#detail'); if (inside) D.back.push(D.id); openItem(+b.dataset.item, !inside); }
  else if ('back' in b.dataset) openItem(D.back.pop());
  else if ('close' in b.dataset) closeItem();
  else if (b.dataset.node) { M.node = M.node === b.dataset.node ? '' : b.dataset.node; drawPerks(); }
  else if (b.dataset.step) setPoints(M.points + +b.dataset.step);
  else if (b.id === 'p-steady' || b.id === 'p-luck') { M.luck = b.id === 'p-luck'; M.node = ''; localStorage.setItem('midway-luck', M.luck ? '1' : ''); drawPerks(); }
  else if (b.dataset.event) { M.hero = +b.dataset.event; M.node = ''; localStorage.setItem('midway-hero', M.hero); if (b.closest('.mates')) scrollTo({ top: 0, behavior: 'smooth' }); tick(); }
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
