"""Makes src-tauri/src/event-rounds.json: what winners bought at each shop visit of a Midway of Madness run.

Usage: python tools/rounds.py <folder of runs from OpenDota> [--stats | --check]
Each file is {"win", "start", "p": [{"hero_id", "purchase_log", "gold_t"}]}. All four players shop together between
rounds, so a run's purchases fall into 11 visits with minutes between them. Runs that don't are left out.
"""
import bisect, collections, glob, json, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); SRC = os.path.join(HERE, '..', 'src-tauri', 'src')
D = json.load(open(os.path.join(SRC, 'event-data.json'), encoding='utf8'))['items']
ID = {v['key']: int(k) for k, v in D.items() if not v['key'].startswith('recipe')}
# Visit name, the round it follows, and the most an item can cost in that shop (from the event's game file).
SHOPS = [('Stage 1-2', '1-1', 1000), ('Stage 1-3', '1-2', 2000), ('Stage 1 finale', '1-3', 3000), ('Stage 2-1', 'the stage 1 finale and sideshow', 4000),
         ('Stage 2-2', '2-1', 6000), ('Stage 2-3', '2-2', 10000), ('Stage 2 finale', '2-3', 10000), ('Stage 3-1', 'the stage 2 finale and sideshow', 10000),
         ('Stage 3-2', '3-1', 10000), ('Stage 3-3', '3-2', 10000), ('Grand finale', '3-3', 10000)]

def parts(i, seen=None):
    seen = set() if seen is None else seen
    for p in D[str(i)]['parts'] if str(i) in D else []:
        if p not in seen: seen.add(p); parts(p, seen)
    return seen

def visits(run):
    """Start and end of each shop visit, or None when the run doesn't split cleanly."""
    t = sorted(x['time'] for p in run['p'] for x in p['purchase_log'] or [] if x['time'] > 30)
    out = []
    for x in t:
        if not out or x - out[-1][1] > 60: out.append([x, x])
        else: out[-1][1] = x
    # People shop before and after a sideshow, which is one stop here.
    while len(out) > 11:
        gap, i = min((b[0] - a[1], i) for i, (a, b) in enumerate(zip(out, out[1:])))
        if gap > 110: return None
        out[i][1] = out.pop(i + 1)[1]
    return out if len(out) == 11 else None

def main():
    rows, skipped, when = [], 0, []
    unknown = collections.Counter(); spans = [[] for _ in SHOPS]
    for f in glob.glob(os.path.join(sys.argv[1], '*.json')):
        run = json.load(open(f)); v = visits(run)
        if not v: skipped += 1; continue
        when.append(run['start'])
        for s, x in enumerate(v): spans[s].append(x[0])
        for p in run['p']:
            log = p['purchase_log']
            if not log: continue  # OpenDota can't read the first player's purchases
            shop = []
            for a, b in v:
                got = set()
                for x in log:
                    if a <= x['time'] <= b and not x['key'].startswith('recipe'):
                        if x['key'] in ID: got.add(ID[x['key']])
                        else: unknown[x['key']] += 1
                used = set().union(*[parts(i) for i in got]) if got else set()
                shop.append(got - used)
            gold = p['gold_t']; earned = [gold[min(len(gold) - 1, a // 60)] for a, _ in v]
            rows.append((p['hero_id'], run['win'], shop, earned))
    return rows, skipped, when, unknown, spans

def build(rows, when, pull=100, weight=2.0, worst=-0.02):
    """pull: how many purchases of evidence it takes to believe a result half way. Picked by tools/rounds.py --check."""
    n = collections.Counter(); wins = collections.Counter(); every = collections.defaultdict(lambda: [0, 0]); own = collections.defaultdict(lambda: [0, 0])
    golds = collections.defaultdict(list)
    for h, w, shop, earned in rows:
        n[h] += 1; wins[h] += w; golds[h].append(earned)
    # Rich players win more whatever they buy, so each player is compared with others who had similar gold at that shop.
    cuts = []; rich = []
    for s in range(len(SHOPS)):
        g = sorted(r[3][s] for r in rows); cuts.append([g[len(g) * q // 5] for q in range(1, 5)]); t = [[0, 0] for _ in range(5)]
        for h, w, _, e in rows:
            b = bisect.bisect_right(cuts[s], e[s]); t[b][0] += 1; t[b][1] += w - wins[h] / n[h]
        rich.append([x[1] / max(1, x[0]) for x in t])
    for h, w, shop, e in rows:
        for s, got in enumerate(shop):
            extra = w - wins[h] / n[h] - rich[s][bisect.bisect_right(cuts[s], e[s])]
            for i in got:
                own[h, s, i][0] += 1; own[h, s, i][1] += extra; every[s, i][0] += 1; every[s, i][1] += extra
    buys = collections.Counter((h, s, i) for h, w, shop, _ in rows if w for s, got in enumerate(shop) for i in got)
    heroes = {}
    for h in sorted(n):
        shops = []
        for s in range(len(SHOPS)):
            # Small parts matter early on. Later the question is what to finish, so cheap items drop out.
            least = [0, 0, 900, 900, 1900, 1900, 2900, 2900, 2900, 2900, 2900][s]; c = []
            for (hh, ss, i), (k, x) in own.items():
                share = buys[h, s, i] / max(1, wins[h])
                if hh != h or ss != s or k < 4 or share < 0.05 or not (D[str(i)]['cost'] >= least or D[str(i)]['key'] == 'aghanims_shard'): continue
                # The hero's own results lean on everyone else's with the same purchase, which lean on no effect.
                an, ax = every[s, i]; lean = (ax - x) / (an - k + pull); edge = (x + pull * lean) / (k + pull)
                if edge >= worst: c.append((edge, share, k, i))
            c.sort(key=lambda x: (-(x[1] + weight * x[0]), x[3]))
            shops.append([[i, round(sh, 3), round(e, 3), k] for e, sh, k, i in c[:5]])
        g = list(zip(*golds[h])); heroes[h] = {'runs': n[h], 'wins': wins[h], 'gold': [int(sorted(x)[len(x) // 2]) for x in g], 'shops': shops}
    return {'from': min(when), 'to': max(when), 'shops': [{'name': a, 'after': b, 'max': m} for a, b, m in SHOPS], 'heroes': heroes}

def check(rows, when):
    """Picks from part of the runs, scored on the rest: do buyers of the first pick beat equally rich players of that hero?"""
    games = [rows[i:i + 3] for i in range(0, len(rows), 3)]
    for pull, weight in ((25, 2), (100, 2), (100, 4), (200, 2), (200, 6), (100, 0)):
        got = [[0, 0.0], [0, 0.0]]
        for fold in range(5):
            tr = [r for k, g in enumerate(games) if k % 5 != fold for r in g]; te = [r for k, g in enumerate(games) if k % 5 == fold for r in g]
            out = build(tr, when, pull, weight)['heroes']; nh = collections.Counter(r[0] for r in te); wh = collections.Counter(r[0] for r in te if r[1])
            for s in range(len(SHOPS)):
                g = sorted(r[3][s] for r in te); cut = [g[len(g) * q // 5] for q in range(1, 5)]; t = [[0, 0] for _ in range(5)]
                ex = [(r, bisect.bisect_right(cut, r[3][s]), r[1] - wh[r[0]] / nh[r[0]]) for r in te]
                for _, b, x in ex: t[b][0] += 1; t[b][1] += x
                for r, b, x in ex:
                    picks = [p[0] for p in out[r[0]]['shops'][s]]; z = x - t[b][1] / t[b][0]
                    if picks and picks[0] in r[2][s]: got[0][0] += 1; got[0][1] += z
                    if set(picks) & r[2][s]: got[1][0] += 1; got[1][1] += z
        print(f'pull {pull} weight {weight}: first pick {got[0][1] / got[0][0]:+.1%} on {got[0][0]}, any pick {got[1][1] / got[1][0]:+.1%} on {got[1][0]}')

if __name__ == '__main__':
    rows, skipped, when, unknown, spans = main()
    if '--check' in sys.argv: check(rows, when); sys.exit()
    out = build(rows, when)
    json.dump(out, open(os.path.join(SRC, 'event-rounds.json'), 'w'), separators=(',', ':'))
    print(len(when), 'runs used,', skipped, 'skipped,', len(rows), 'players; fewest per hero', min(h['runs'] for h in out['heroes'].values()), len(out['heroes']), 'heroes')
    if '--stats' in sys.argv:
        print('unknown', unknown.most_common(15)); print('visit start, median', [f'{sorted(x)[len(x)//2]//60}:{sorted(x)[len(x)//2]%60:02}' for x in spans])
        for s, (name, _, top) in enumerate(SHOPS):
            c = sorted((D[str(i)]['cost'] for _, _, sh, _ in rows for i in sh[s] if not D[str(i)]['parts']), reverse=True)
            over = sum(x > top for x in c); print(name, 'max allowed', top, 'over', over, 'of', len(c), c[:4])
        for h in (128, 35, 104, 5):
            x = out['heroes'].get(h)
            if x:
                print('\nhero', h, x['runs'], 'runs', x['wins'], 'wins')
                for s, sh in enumerate(x['shops']): print(' ', SHOPS[s][0], x['gold'][s], ', '.join(f"{D[str(i)]['name']} {a:.0%} {e:+.0%} n{k}" for i, a, e, k in sh))
