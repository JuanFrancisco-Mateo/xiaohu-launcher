"""What the card does with a frame, read out of logs of Xiaohu Native. It reads only, and needs nothing but Python.

  py -I parts_card.py passes <log | run folder | pattern> ... [--md FILE] [--skip 15] [--least 0.01] [--against <log | run folder>]
      One table a run out of a drive with XIAOHU_NATIVE_PC_RENDER_TIMES=3 (for instance E:\\vt\\post\\runs\\opus-gpunow-*): milliseconds of the card
      for each pass, the card's whole time, its memory and the line "card memory breakdown"; with several runs one table of all of them first.
      --against: each run held against an older one, pass by pass: what grew and what shrank.

  py -I parts_card.py turns <log | run folder | pattern> ... [--md FILE] [--ground <log | run folder>] [--rows 14]
      A drive in which parts take turns (XIAOHU_NATIVE_PC_PARTS=...) with XIAOHU_NATIVE_PC_RENDER_TIMES=3 and XIAOHU_NATIVE_PC_PARTS_CARD=1: for each
      part what the card's time is with it and without it, the difference, its error and a verdict, for the whole frame and for every pass; and the
      memory on the card, against a drive without the parts (--ground) if there is one.

  py -I parts_card.py selftest
      Makes up a drive with known differences and looks whether they come out.

How the turns are reckoned: a turn and the one behind it are opposite in every part. For each such pair, first minus second is the sum of the parts'
differences, each with the sign it has in that pair, plus what the game did meanwhile. All pairs of a drive give one least-squares fit with a constant
(what a second half is longer for by itself); the error is two-sided 95 % from what the fit leaves over. Pairs with a long frame, with a wrong number
of frames or far off the others are left out, and the report says how many."""
import glob, math, os, re, statistics as st, sys

LEAST_MS = 0.15    # less of the card's time is not worth a switch (rules of 1 January 2027)
LEAST_MIB = 100
ROW = [1, 1, 0, 1, 1, 1, 0, 0, 0, 1, 0]   # engine/parts.rs: the row of the table for twelve runs

TS = re.compile(r'^\d{4}-\d\d-(\d\d)T(\d\d):(\d\d):(\d\d\.\d+)Z')
ENTRY = re.compile(r' \| ([\d.]+) ms \(([\d.]+)x(?:, ([\d.]+) cmds)?\) (.*?)(?= \| [\d.]+ ms \(|$)')
HEAD = re.compile(r'worked ([\d.]+) ms of ([\d.]+) in ([\d.]+) lists, ([\d.]+) ms of it in (\d+) kinds more than these:')
OVER = re.compile(r"the card's time per frame over (\d+) frames \((\d+) lists had no clock\):(.*)$")
GROUP = re.compile(r' \| ([^|(]+?) ([\d.]+) ms \(')
SHOWN = re.compile(r' ([\d.]+) fps, ([\d.]+) ms a frame.*?; (\d+) of (\d+) MiB on the card, (\d+) beside it')
TURN = re.compile(r"the card's time in turn (\d+) \(on: ([^)]*)\): (\d+) frames in ([\d.]+) ms, (\d+) long, (\d+) lists too late;"
                  r"(?: (\d+) of (\d+) MiB on the card, (\d+) beside it;)? graphics ([\d.]+) ms of ([\d.]+) in (\d+) lists;"
                  r" compute ([\d.]+) ms of ([\d.]+) in (\d+) lists;(.*)$")
THESE = re.compile(r'parts: these take turns of (\d+) frames from here on: (.*)$')
BD = re.compile(r'(\d+) MiB DXGI local.*?files \d+ \(shown \d+, later (\d+), free (\d+)\)')
OWN = re.compile(r'parts: (\S+): frames ([\d.]+) ms (shorter|longer) with it, give or take ([\d.]+) \((\d+) rounds\)')


def find(arg):
    """Logs for what was named: a log, a run's folder, or a pattern of either."""
    out = []
    for p in sorted(glob.glob(arg)) or [arg]:
        if os.path.isdir(p):
            logs = sorted(glob.glob(os.path.join(p, 'logs', '*.log')) or glob.glob(os.path.join(p, '*.log')), key=os.path.getmtime)
            out += logs[-1:]
        elif os.path.isfile(p):
            out.append(p)
    return out


def run_of(path):
    d = os.path.dirname(os.path.abspath(path))
    return os.path.basename(os.path.dirname(d)) if os.path.basename(d).lower() == 'logs' else os.path.splitext(os.path.basename(path))[0]


def asked_of(path):
    """What the runner wrote down about the run, if it did."""
    r = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(path))), 'result.txt')
    try:
        for l in open(r, encoding='utf-8', errors='replace'):
            i = l.find('native: scene')
            if i >= 0:
                return l[i + 8:].strip()
    except OSError:
        pass
    return ''


def load(path):
    d = dict(path=path, run=run_of(path), asked=asked_of(path), start=None, end=None, last=0.0, looks=[], purposes=[], shown=[], breakdown=[],
             turns=[], words=[], turn_frames=0, own={}, errors=0, panics=0)
    t = 0.0
    for l in open(path, encoding='utf-8', errors='replace'):
        m = TS.match(l)
        if m:
            t = int(m[1]) * 86400 + int(m[2]) * 3600 + int(m[3]) * 60 + float(m[4])
            d['last'] = t
        if ' ERROR ' in l:
            d['errors'] += 1
        if 'panicked at' in l:
            d['panics'] += 1
        if 'test drive: START' in l and d['start'] is None:
            d['start'] = t
        elif 'test drive: END' in l:
            d['end'] = t
        if "the card's time" in l:
            m = OVER.search(l)
            if m:
                queues, kinds = {}, {}
                for n, seg in enumerate(m[3].split('; the compute queue ')):
                    seg = seg.rstrip().rstrip(';')
                    h = HEAD.search(seg)
                    if not h:
                        continue
                    q = 'gc'[n]
                    queues[q] = tuple(float(x) for x in h.groups())
                    for a, x, c, name in ENTRY.findall(seg[h.end():]):
                        kinds[(q, name.strip())] = (float(a), float(x), float(c or 0))
                d['looks'].append((t, int(m[1]), int(m[2]), queues, kinds))
                continue
            m = TURN.search(l)
            if m:
                kinds = {}
                for e in m[16].split(' ## ')[1:]:
                    f = e.rstrip().split(' ', 4)
                    if len(f) == 5:
                        kinds[(f[0], f[4])] = (float(f[1]), int(f[2]), int(f[3]))
                d['turns'].append(dict(n=int(m[1]), on=[w.strip() for w in m[2].split(',') if w.strip()], frames=int(m[3]), took=float(m[4]), long=int(m[5]),
                                       late=int(m[6]), mem=(int(m[7]), int(m[8]), int(m[9])) if m[7] else None, g=float(m[10]), gspan=float(m[11]),
                                       glists=int(m[12]), c=float(m[13]), clists=int(m[15]), kinds=kinds, t=t))
                continue
            if "what the card's time per frame went to" in l:
                g = {}
                for n, seg in enumerate(l.split('went to:', 1)[1].split('; on the compute queue')):
                    for name, ms in GROUP.findall(seg):
                        g[('gc'[min(n, 1)], name.replace('on the graphics queue', '').strip())] = float(ms)
                d['purposes'].append((t, g))
                continue
        if 'MiB on the card' in l:
            m = SHOWN.search(l)
            if m:
                d['shown'].append((t, float(m[1]), float(m[2]), int(m[3]), int(m[4]), int(m[5])))
        if 'card memory breakdown:' in l:
            d['breakdown'].append((t, l.split('card memory breakdown:', 1)[1].strip()))
        if ' parts: ' in l:
            m = THESE.search(l)
            if m:
                d['turn_frames'], d['words'] = int(m[1]), [w.strip() for w in m[2].split(',')]
            m = OWN.search(l)
            if m:
                d['own'][m[1]] = ((-1 if m[3] == 'shorter' else 1) * float(m[2]), float(m[4]), int(m[5]))
    return d


def window(d, skip):
    """From so many seconds behind the drive's start to its end."""
    if d['start'] is None:
        return (0.0, d['last'] + 1, False)
    return (d['start'] + skip, (d['end'] if d['end'] and d['end'] > d['start'] + skip else d['last']) + 0.5, True)


def memory_of(d, a, b):
    rows = [r for r in d['shown'] if a <= r[0] <= b] + [(t['t'], 0, 0) + t['mem'] for t in d['turns'] if t['mem'] and a <= t['t'] <= b]
    bd = [r for r in d['breakdown'] if a <= r[0] <= b] or d['breakdown'][-1:]
    if not rows:
        return None
    used = [r[3] for r in rows]
    # (What the files keep for later, and what is free in their heaps, fills whatever the card has left: two drives differ by hundreds of MiB in that alone.)
    needed = [int(m[1]) - int(m[2]) - int(m[3]) for m in (BD.search(r[1]) for r in bd) if m]
    return dict(median=st.median(used), most=max(used), last=used[-1], room=rows[-1][4], beside=st.median(r[5] for r in rows), beside_most=max(r[5] for r in rows),
                breakdown=bd[-1][1] if bd else '', n=len(rows), needed=st.median(needed) if needed else None, needed_most=max(needed) if needed else None)


def passes_of(d, skip):
    """The card's time per frame pass by pass over the drive, each look weighed by its frames."""
    a, b, drive = window(d, skip)
    looks, before = [], None
    for look in d['looks']:
        # (A line of the clock for all frames tells of the time since the line before it, so that one must lie in the drive too; a look at a few frames
        # now and then stands for itself.)
        if not drive or a <= look[0] <= b and (look[1] <= 64 or before is not None and before >= a):
            looks.append(look)
        before = look[0]
    frames = sum(l[1] for l in looks)
    if not frames:
        return None
    sums, q = {}, {'g': [0.0] * 5, 'c': [0.0] * 5}
    for _, n, _, queues, kinds in looks:
        for k, (ms, x, c) in kinds.items():
            s = sums.setdefault(k, [0.0, 0.0, 0.0])
            s[0] += ms * n; s[1] += x * n; s[2] += c * n
        for k, v in queues.items():
            for i in range(5):
                q[k][i] = q[k][i] + v[i] * n if i < 4 else max(q[k][i], v[i])
    kinds = {k: tuple(x / frames for x in v) for k, v in sums.items()}
    queues = {k: [x / frames for x in v[:4]] + [v[4]] for k, v in q.items()}
    purposes = {}
    ps = [p for p in d['purposes'] if a <= p[0] <= b] or ([] if drive else d['purposes'])
    for _, g in ps:
        for k, ms in g.items():
            purposes[k] = purposes.get(k, 0.0) + ms / len(ps)
    shown = [r for r in d['shown'] if a <= r[0] <= b]
    return dict(frames=frames, looks=len(looks), kinds=kinds, queues=queues, purposes=purposes, without=sum(l[2] for l in looks), drive=drive,
                seconds=(b - a) if drive else 0, shown_ms=st.mean(r[2] for r in shown) if shown else 0.0, memory=memory_of(d, a, b))


def needed_words(m):
    return '' if m['needed'] is None else '; **%d MiB needed** (on the card, less what the files keep for later and what is free in their heaps; at most %d)' % (m['needed'], m['needed_most'])


def cell(name):
    return name.replace(' | ', ' / ').replace('|', '/')


def passes_table(d, p, least):
    out = ['## ' + d['run'], '']
    out.append('`%s`' % d['path'])
    if d['asked']:
        out.append('')
        out.append('asked for: ' + d['asked'])
    g, c = p['queues']['g'], p['queues']['c']
    named = sum(v[0] for k, v in p['kinds'].items() if k[0] == 'g')
    out += ['', '- counted: %s%d frames in %d looks%s; a frame as shown took %.2f ms (%.1f fps); %d ERROR lines, %d panics in the whole log' % (
        '**ONLY** ' if p['frames'] < 500 else '', p['frames'], p['looks'], ', from %.0f s behind the drive\'s start to its end (%.0f s)' % (ARGS['skip'], p['seconds']) if p['drive'] else ' of the WHOLE log (no test drive in it)',
        p['shown_ms'], 1000 / p['shown_ms'] if p['shown_ms'] else 0, d['errors'], d['panics'])]
    out.append('- **the card\'s whole time: %.2f ms a frame** on the graphics queue (%.2f from its first list to its last, so %.2f ms idle between lists), %.0f lists; the passes below add up to %.2f ms'
               % (g[0], g[1], g[1] - g[0], g[2], named + g[3]))
    if p['shown_ms']:
        out.append('- of a frame as shown (%.2f ms) the graphics queue works %.2f ms: **%.2f ms a frame it does not work**%s' % (p['shown_ms'], g[0], p['shown_ms'] - g[0],
                   ' (few frames were looked at: a hint, no measure)' if p['frames'] < 500 else ''))
    if c[0] > 0.005:
        out.append('- the compute queue beside it: %.2f ms a frame in %.0f lists (its work overlaps the graphics queue\'s in time)' % (c[0], c[2]))
    if p['without']:
        out.append('- %d lists had no clock' % p['without'])
    m = p['memory']
    if m:
        out.append('- memory: %d of %d MiB on the card (median of %d readings; at most %d), %d MiB beside it (at most %d)%s' % (m['median'], m['room'], m['n'], m['most'], m['beside'], m['beside_most'], needed_words(m)))
        if m['breakdown']:
            out.append('- card memory breakdown (the last of the drive): ' + m['breakdown'])
    if p['purposes']:
        by = sorted(p['purposes'].items(), key=lambda kv: -kv[1])
        out.append('- by what it is for: ' + ', '.join('%s%s %.2f' % ('' if k[0] == 'g' else '(compute queue) ', k[1], v) for k, v in by if v >= 0.005))
    rows = sorted(p['kinds'].items(), key=lambda kv: -kv[1][0])
    both = any(k[0] == 'c' and v[0] >= least for k, v in rows)
    out += ['', '| # | ms | %% | sum | times | commands | %spass |' % ('queue | ' if both else ''), '|---|---|---|---|---|---|%s---|' % ('---|' if both else '')]
    run, small, n = 0.0, [0, 0.0], 0
    for k, (ms, x, cmds) in rows:
        if k[0] == 'c' and not both and ms < least:
            continue
        if ms < least:
            small[0] += 1; small[1] += ms
            continue
        n += 1
        if k[0] == 'g':
            run += ms
        out.append('| %d | %.3f | %.1f | %s | %.1f | %.0f | %s%s |' % (n, ms, 100 * ms / g[0] if g[0] else 0, '%.2f' % run if k[0] == 'g' else '', x, cmds,
                                                                 ('graphics | ' if k[0] == 'g' else 'compute | ') if both else '', cell(k[1])))
    if small[0]:
        out.append('| | %.3f | %.1f | | | | %s%d more, each under %.3g ms |' % (small[1], 100 * small[1] / g[0] if g[0] else 0, ' | ' if both else '', small[0], least))
    if g[3] > 0.0005:
        out.append('| | %.3f | %.1f | | | | %s%d kinds the log did not name |' % (g[3], 100 * g[3] / g[0] if g[0] else 0, ' | ' if both else '', g[4]))
    return out


def all_runs_table(done, least):
    """Every pass in every run, beside each other."""
    names = {}
    for d, p in done:
        for k, v in p['kinds'].items():
            if k[0] == 'g':
                names[k] = max(names.get(k, 0.0), v[0])
    out = ['## All runs beside each other (ms of the card a frame, graphics queue)', '']
    out.append('| pass | ' + ' | '.join(d['run'].replace('opus-gpunow-', '') for d, _ in done) + ' |')
    out.append('|---|' + '---|' * len(done))
    row = lambda name, f: out.append('| %s | ' % name + ' | '.join(f(d, p) for d, p in done) + ' |')
    row('**the card\'s whole time**', lambda d, p: '**%.2f**' % p['queues']['g'][0])
    row('a frame as shown', lambda d, p: '%.2f' % p['shown_ms'])
    row('frames a second', lambda d, p: '%.1f' % (1000 / p['shown_ms'] if p['shown_ms'] else 0))
    row("a frame as shown less the card's whole time", lambda d, p: '%.2f' % (p['shown_ms'] - p['queues']['g'][0]))
    row("of that between a frame's first and last list", lambda d, p: '%.2f' % (p['queues']['g'][1] - p['queues']['g'][0]))
    row('the compute queue beside it', lambda d, p: '%.2f' % p['queues']['c'][0])
    row('frames counted', lambda d, p: '%d' % p['frames'])
    row('MiB on the card (median)', lambda d, p: '%d of %d' % (p['memory']['median'], p['memory']['room']) if p['memory'] else '')
    row('MiB beside it', lambda d, p: '%d' % p['memory']['beside'] if p['memory'] else '')
    row('MiB needed (less what files keep for later)', lambda d, p: '%d' % p['memory']['needed'] if p['memory'] and p['memory']['needed'] is not None else '')
    groups = {}
    for d, p in done:
        for k, v in p['purposes'].items():
            groups[k] = max(groups.get(k, 0.0), v)
    for k in sorted(groups, key=lambda k: -groups[k]):
        if groups[k] >= 0.05:
            row('*all of: %s%s*' % (k[1], '' if k[0] == 'g' else ', on the compute queue'), lambda d, p, k=k: '*%.2f*' % p['purposes'].get(k, 0.0))
    small = 0
    for k in sorted(names, key=lambda k: -names[k]):
        if names[k] < max(least, 0.02):
            small += 1
            continue
        row(cell(k[1]), lambda d, p, k=k: ('%.3f' % p['kinds'][k][0]) if k in p['kinds'] else '')
    if small:
        out.append('| %d more passes, under %.2g ms in every run | ' % (small, max(least, 0.02)) + ' | '.join(
            '%.2f' % sum(v[0] for k, v in p['kinds'].items() if k[0] == 'g' and names[k] < max(least, 0.02)) for d, p in done) + ' |')
    return out


def against_table(d, p, old, po):
    """What grew and what shrank since an older run."""
    out = ['## %s against %s' % (d['run'], old['run']), '']
    g, go = p['queues']['g'], po['queues']['g']
    out.append('- then: ' + (old['asked'] or old['path']))
    out.append('- now: ' + (d['asked'] or d['path']))
    out.append('- the card\'s whole time: %.2f -> %.2f ms a frame (%+.2f); a frame as shown %.2f -> %.2f ms' % (go[0], g[0], g[0] - go[0], po['shown_ms'], p['shown_ms']))
    if p['purposes'] and po['purposes']:
        keys = sorted(set(p['purposes']) | set(po['purposes']), key=lambda k: -abs(p['purposes'].get(k, 0) - po['purposes'].get(k, 0)))
        out += ['', '| by what it is for | then | now | difference |', '|---|---|---|---|']
        for k in keys:
            a, b = po['purposes'].get(k, 0.0), p['purposes'].get(k, 0.0)
            if max(a, b) >= 0.03:
                out.append('| %s%s | %.2f | %.2f | %+.2f |' % ('' if k[0] == 'g' else '(compute queue) ', k[1], a, b, b - a))
    same = [k for k in p['kinds'] if k in po['kinds']]
    if sum(p['kinds'][k][0] for k in same) < 0.5 * sum(v[0] for v in p['kinds'].values()):
        return out + ['', 'The two logs name the card\'s work differently (one by pass, XIAOHU_NATIVE_PC_RENDER_TIMES=3, the other by program), or at another size: only the '
                      'sums above can be held against each other, not pass against pass.']
    keys = sorted(set(p['kinds']) | set(po['kinds']), key=lambda k: p['kinds'].get(k, (0,))[0] - po['kinds'].get(k, (0,))[0])
    rows = [(k, po['kinds'].get(k, (0.0, 0, 0)), p['kinds'].get(k, (0.0, 0, 0))) for k in keys]
    for title, pick in (('Shrank', [r for r in rows if r[2][0] - r[1][0] <= -0.03]), ('Grew', [r for r in reversed(rows) if r[2][0] - r[1][0] >= 0.03])):
        out += ['', '**%s** (by 0.03 ms or more; %+.2f ms together)' % (title, sum(r[2][0] - r[1][0] for r in pick)), '', '| pass | then ms | now ms | difference | commands then | now |', '|---|---|---|---|---|---|']
        for k, a, b in pick:
            out.append('| %s%s | %s | %s | %+.3f | %.0f | %.0f |' % ('' if k[0] == 'g' else '(compute queue) ', cell(k[1]), '%.3f' % a[0] if k in po['kinds'] else 'not there',
                                                                 '%.3f' % b[0] if k in p['kinds'] else 'not there', b[0] - a[0], a[2], b[2]))
    rest = [r for r in rows if abs(r[2][0] - r[1][0]) < 0.03]
    out += ['', 'The other %d passes changed by less than 0.03 ms each, %+.2f ms together.' % (len(rest), sum(r[2][0] - r[1][0] for r in rest))]
    return out


# ------------------------------------------------------------------------------------------------------------------ turns

def invert(a):
    n = len(a)
    m = [row[:] + [1.0 if i == j else 0.0 for j in range(n)] for i, row in enumerate(a)]
    for c in range(n):
        piv = max(range(c, n), key=lambda r: abs(m[r][c]))
        if abs(m[piv][c]) < 1e-9:
            return None
        m[c], m[piv] = m[piv], m[c]
        x = m[c][c]
        m[c] = [v / x for v in m[c]]
        for r in range(n):
            if r != c and m[r][c]:
                f = m[r][c]
                m[r] = [v - f * w for v, w in zip(m[r], m[c])]
    return [row[n:] for row in m]


def t95(dof):
    return 1.96 + 2.372 / dof + 2.82 / dof ** 2 if dof > 0 else float('inf')


class Fit:
    """Least squares of pair differences on the parts' signs and a constant."""
    def __init__(self, X):
        self.X, self.n, self.k = X, len(X), len(X[0]) if X else 0
        self.inv = invert([[sum(r[i] * r[j] for r in X) for j in range(self.k)] for i in range(self.k)]) if self.n > self.k else None

    def of(self, y):
        """For each column: its share, and the half width of 95 %; and what is left over of each pair."""
        xty = [sum(r[i] * v for r, v in zip(self.X, y)) for i in range(self.k)]
        b = [sum(self.inv[i][j] * xty[j] for j in range(self.k)) for i in range(self.k)]
        res = [v - sum(bi * xi for bi, xi in zip(b, r)) for r, v in zip(self.X, y)]
        dof = self.n - self.k
        s2 = sum(e * e for e in res) / dof
        return [(b[i], t95(dof) * math.sqrt(max(s2 * self.inv[i][i], 0.0))) for i in range(self.k)], res


def verdict(e, h, least, what='ms'):
    lo, hi = e - h, e + h
    if hi <= -least:
        return 'WORTH IT: surely %.2f %s less' % (-hi, what)
    if hi < 0:
        return 'LESS, and likely worth it' if e <= -least else 'LESS, but too little: surely under %.2f' % least if lo > -least else 'LESS, but perhaps under %.2f' % least
    if lo > 0:
        return 'MORE: it costs'
    if lo > -least and hi < least:
        return 'NOTHING: surely under %.2f either way' % least
    return 'CANNOT TELL: this drive is sure to %.2f only' % h


def turns_of(d):
    """The pairs of a drive and what each part is worth in them."""
    words = [w.replace(' (NOT in place)', '') for w in d['words']]
    absent = [w.replace(' (NOT in place)', '') for w in d['words'] if 'NOT in place' in w]
    by = {t['n']: t for t in d['turns']}
    if not words:
        words = sorted({w for t in d['turns'] for w in t['on']})
    if not by or not words:
        return None
    usual = st.mode(t['frames'] for t in d['turns'])
    pairs, left = [], dict(alone=0, long=0, frames=0, late=0, far=0)
    for n in sorted(by):
        if n % 2:
            if n - 1 not in by:
                left['alone'] += 1
            continue
        a, b = by[n], by.get(n + 1)
        if not b:
            left['alone'] += 1
        elif a['long'] or b['long']:
            left['long'] += 1
        elif a['frames'] != usual or b['frames'] != usual:
            left['frames'] += 1
        elif a['late'] > 2 or b['late'] > 2:
            left['late'] += 1
        else:
            pairs.append((a, b))
    per = lambda t, f: f(t) / t['frames']
    whole = {'the card, graphics queue': lambda t: t['g'], 'the compute queue beside it': lambda t: t['c'], 'all passes added up': lambda t: sum(v[0] for k, v in t['kinds'].items() if k[0] == 'g'),
             'a frame as shown': lambda t: t['took']}
    sign = lambda a: [1.0 if w in a['on'] else -1.0 for w in words] + [1.0]
    fit = Fit([sign(a) for a, _ in pairs])
    if fit.inv is None:
        return dict(words=words, absent=absent, pairs=pairs, left=left, usual=usual, fit=None)
    # (Pairs far off the others in the card's whole time: something else happened in one half.)
    _, res = fit.of([per(a, whole['the card, graphics queue']) - per(b, whole['the card, graphics queue']) for a, b in pairs])
    mad = st.median(abs(e - st.median(res)) for e in res) * 1.4826
    keep = [i for i, e in enumerate(res) if mad == 0 or abs(e - st.median(res)) <= 5 * mad]
    if len(keep) < len(pairs) and len(keep) > len(words) + 3:
        left['far'] = len(pairs) - len(keep)
        pairs = [pairs[i] for i in keep]
        fit = Fit([sign(a) for a, _ in pairs])
    out = dict(words=words, absent=absent, pairs=pairs, left=left, usual=usual, fit=fit, whole={}, kinds={}, means={}, memory={})
    turns = [t for pair in pairs for t in pair]
    def means(f):
        m = []
        for w in words:
            on, off = [f(t) for t in turns if w in t['on']], [f(t) for t in turns if w not in t['on']]
            m.append((st.mean(off) if off else 0.0, st.mean(on) if on else 0.0))
        return m
    for name, f in whole.items():
        g = lambda t, f=f: per(t, f)
        out['whole'][name] = (fit.of([g(a) - g(b) for a, b in pairs])[0], means(g))
    names = sorted({k for t in turns for k in t['kinds']})
    for k in names:
        g = lambda t, k=k: t['kinds'].get(k, (0.0, 0, 0))[0] / t['frames']
        c = lambda t, k=k: t['kinds'].get(k, (0.0, 0, 0))[2] / t['frames']
        out['kinds'][k] = (fit.of([g(a) - g(b) for a, b in pairs])[0], means(g), means(c))
    if all(t['mem'] for t in turns):
        out['memory'] = fit.of([float(a['mem'][0] - b['mem'][0]) for a, b in pairs])[0]
    return out


def turns_report(d, rows, ground=None):
    out = ['## ' + d['run'], '', '`%s`' % d['path']]
    if d['asked']:
        out += ['', 'asked for: ' + d['asked']]
    r = turns_of(d)
    a, b, _ = window(d, 0)
    mem = memory_of(d, a, b)
    if r is None:
        out += ['', 'NO TURNS of the card in this log (it needs XIAOHU_NATIVE_PC_PARTS=..., XIAOHU_NATIVE_PC_RENDER_TIMES=3 and XIAOHU_NATIVE_PC_PARTS_CARD=1).']
    else:
        left = r['left']
        why = ', '.join('%d %s' % (v, {'alone': 'without the other half', 'long': 'with a long frame', 'frames': 'with another number of frames', 'late': 'with lists too late',
                                    'far': 'far off the others'}[k]) for k, v in left.items() if v)
        out += ['', '- parts: %s; turns of %d frames, %d of them counted; %d turns read, **%d pairs used**%s' % (
            ', '.join(r['words']), d['turn_frames'], r['usual'], len(d['turns']), len(r['pairs']), ' (left out: %s)' % why if why else '')]
        if r['absent']:
            out.append('- **NOT in place in this run, so nothing is said of them: %s**' % ', '.join(r['absent']))
        out.append('- %d ERROR lines, %d panics in the log' % (d['errors'], d['panics']))
        if r['fit'] is None:
            out += ['', 'TOO FEW PAIRS to say anything (%d for %d parts).' % (len(r['pairs']), len(r['words']))]
        else:
            noise = None
            out += ['', '### The whole frame', '', '| part | what | without | with | difference | give or take (95 %) | verdict |', '|---|---|---|---|---|---|---|']
            for i, w in enumerate(r['words']):
                for name, (fitted, means) in r['whole'].items():
                    e, h = fitted[i]
                    if name == 'the compute queue beside it' and max(means[i]) < 0.005:
                        continue
                    v = verdict(e, h, LEAST_MS) if name == 'the card, graphics queue' else ('%.1f -> %.1f fps' % (1000 / means[i][0], 1000 / means[i][1]) if name == 'a frame as shown' and min(means[i]) > 0 else '')
                    if w == 'nothing':
                        v = 'does nothing: what comes out here is what the drive cannot tell' if name == 'the card, graphics queue' else ''
                    out.append('| %s | %s | %.3f | %.3f | **%+.3f** | %.3f | %s |' % ('**%s**' % w if name == 'the card, graphics queue' else '', name, means[i][0], means[i][1], e, h, v))
                if w in d['own']:
                    e, h, n = d['own'][w]
                    out.append('| | the engine\'s own count of frames as shown | | | %+.2f | %.2f | %d rounds |' % (e, h, n))
                if r['memory']:
                    e, h = r['memory'][i]
                    out.append('| | MiB on the card while it is on | | | %+.0f | %.0f | %s |' % (e, h, 'memory seldom follows a turn: see the drives below' if abs(e) <= h else 'it follows the turns'))
            for i, w in enumerate(r['words']):
                if w == 'nothing' or w in r['absent']:
                    continue
                sure = sorted(((k, v) for k, v in r['kinds'].items() if abs(v[0][i][0]) > 1.5 * v[0][i][1] and abs(v[0][i][0]) >= 0.003), key=lambda kv: kv[1][0][i][0])
                others = sum(v[0][i][0] for k, v in r['kinds'].items() if k[0] == 'g') - sum(v[0][i][0] for k, v in sure if k[0] == 'g')
                out += ['', '### %s, pass by pass' % w, '', 'Passes whose difference is more than one and a half times its 95 %% error, so far fewer than one in a hundred by chance (%d of %d); the others add up to %+.3f ms.'
                        % (len(sure), len(r['kinds']), others), '', '| pass | without ms | with ms | difference | give or take | commands without | with | |', '|---|---|---|---|---|---|---|---|']
                shown = sure if len(sure) <= 2 * rows else sure[:rows] + sure[-rows:]
                for k, (fitted, means, cmds) in shown:
                    e, h = fitted[i]
                    out.append('| %s%s | %.3f | %.3f | **%+.3f** | %.3f | %.0f | %.0f | %s |' % ('' if k[0] == 'g' else '(compute queue) ', cell(k[1]), means[i][0], means[i][1], e, h, cmds[i][0], cmds[i][1],
                                                                                   'less' if e < 0 else 'MORE'))
                if len(shown) < len(sure):
                    out.append('| %d more between them | | | %+.3f | | | | |' % (len(sure) - len(shown), sum(v[0][i][0] for k, v in sure[rows:-rows])))
    out += ['', '### Memory on the card', '']
    if mem:
        out.append('- this drive: %d of %d MiB on the card (median of %d readings; at most %d), %d MiB beside it (at most %d)%s' % (mem['median'], mem['room'], mem['n'], mem['most'], mem['beside'], mem['beside_most'], needed_words(mem)))
        if mem['breakdown']:
            out.append('- card memory breakdown (the last): ' + mem['breakdown'])
    else:
        out.append('- no reading in this log')
    if ground:
        # (Over the same seconds of both drives: a longer one has come further and holds more.)
        ga, gb, _ = window(ground, 0)
        both = min(b - a, gb - ga)
        gm, mm = memory_of(ground, ga, ga + both), memory_of(d, a, a + both)
        if gm and mm:
            out.append('- against %s (without), over the first %.0f s of both drives: %d of %d MiB on the card there and %d here, %d beside it there and %d here' % (
                ground['run'], both, gm['median'], gm['room'], mm['median'], gm['beside'], mm['beside']))
            if gm['needed'] is not None and mm['needed'] is not None:
                dm = mm['needed'] - gm['needed']
                out.append('- **needed: %d MiB there, %d here: %+d MiB** (at most %d and %d): %s' % (gm['needed'], mm['needed'], dm, gm['needed_most'], mm['needed_most'],
                           'WORTH IT: %d MiB less' % -dm if dm <= -LEAST_MIB else 'MORE memory' if dm >= LEAST_MIB else 'under %d MiB either way' % LEAST_MIB))
            else:
                out.append('- no line "card memory breakdown" in one of them: what the files keep for later fills the card, so the plain numbers above say little')
            if gm['breakdown']:
                out.append('- its card memory breakdown: ' + gm['breakdown'])
    out.append('- A part that takes turns is in place all the time, and memory it frees or takes seldom follows a turn of a second: for memory hold a drive with the part on throughout against one without.')
    return out


def selftest():
    """A drive made up with what the engine would write: two parts that change a pass each, one that does nothing, a game that gets slower, and a hitch."""
    import random
    rnd = random.Random(7)
    words, frames, counted = ['probe_rest', 'sky_rest', 'nothing'], 60, 46
    true = {'probe_rest': ('pass [lighting | cs | gi/probes]', -0.40), 'sky_rest': ('pass [sky and environment prepass | cs | volumetrics/sky]', -0.06)}
    lines = ['2027-01-01T10:00:00.000000Z  WARN xiaohu_native_pc::test_drive: test drive: START at 0/0/0',
             '2027-01-01T10:00:00.100000Z  INFO xiaohu_native_pc::engine::parts: parts: these take turns of 60 frames from here on: probe_rest, sky_rest, nothing']
    for turn in range(288):
        pair, second = turn // 2 % 12, turn % 2
        on = [w for i, w in enumerate(words) if (pair < 11 and ROW[(i + pair * 5) % 11] == 1) != (second == 1)]
        drift = 0.004 * turn + 0.5 * math.sin(turn / 9.0)
        kinds = {'pass [lighting | cs | gi/probes]': 2.34, 'our own: DLSS': 2.34 + drift * 0.1, 'pass [sky and environment prepass | cs | volumetrics/sky]': 0.33,
                 'pass [g-buffer, opaque | 6RT+D 1704x960 | vehicles]': 0.9 + drift, 'clears': 0.12}
        for w in on:
            if w in true:
                kinds[true[w][0]] += true[w][1]
        kinds = {k: max(v + rnd.gauss(0, 0.02 + 0.03 * v), 0) for k, v in kinds.items()}
        long = 1 if turn == 100 else 0
        total = sum(kinds.values()) * counted
        t = 1 + turn
        lines.append("2027-01-01T10:%02d:%02d.000000Z  INFO xiaohu_native_pc::engine::parts: PC renderer: the card's time in turn %d (on: %s): %d frames in %.1f ms, %d long, 0 lists too late; "
                     "%d of 12010 MiB on the card, 900 beside it; graphics %.3f ms of %.3f in %d lists; compute 0.000 ms of 0.000 in 0 lists;%s" % (
                         t // 60, t % 60, turn, ', '.join(on), counted, (sum(kinds.values()) + 0.6) * counted + (400 if long else 0), long, 9000 + turn // 40, total, total * 1.02, 37 * counted,
                         ''.join(' ## g %.4f %d %d %s' % (v * counted, counted, 3 * counted, k) for k, v in kinds.items())))
    # The line of the engine's own unit test must be read too (render/clock.rs, a_turn_of_the_parts_has_sums_of_its_own).
    own = ("the card's time in turn 4 (on: a, b): 3 frames in 332.0 ms, 1 long, 0 lists too late; 3072 of 8192 MiB on the card, 5 beside it; graphics 2.500 ms of 2.500 in 1 lists; "
           "compute 0.400 ms of 0.400 in 1 lists; ## g 2.0000 1 2 pass [lighting | cs | gi/probes] ## g 0.5000 1 1 our own: DLSS ## c 0.4000 1 1 pass [lighting | cs | gi/probes]")
    m = TURN.search(own)
    assert m and m[2] == 'a, b' and m[7] == '3072' and m[16].split(' ## ')[1] == 'g 2.0000 1 2 pass [lighting | cs | gi/probes]', 'the engine\'s line'
    assert TURN.search(own.replace(' 3072 of 8192 MiB on the card, 5 beside it;', '')), 'without memory'
    path = os.path.join(os.environ.get('TEMP', '.'), 'parts_card_selftest.log')
    open(path, 'w', encoding='utf-8').write('\n'.join(lines) + '\n')
    d = load(path)
    r = turns_of(d)
    assert len(d['turns']) == 288 and r['left']['long'] == 1 and len(r['pairs']) >= 138, (len(d['turns']), r['left'], len(r['pairs']))
    for i, w in enumerate(words):
        e, h = r['whole']['the card, graphics queue'][0][i]
        is_ = true.get(w, ('', 0.0))[1]
        assert abs(e - is_) <= h + 0.01 and h < 0.06, (w, e, h)
        if w in true:
            e, h = r['kinds'][('g', true[w][0])][0][i]
            assert abs(e - is_) <= h + 0.005 and h < 0.02, (w, e, h)
        print('%-11s the card %+.3f give or take %.3f (it is %+.2f): %s' % (w, *r['whole']['the card, graphics queue'][0][i], is_, verdict(*r['whole']['the card, graphics queue'][0][i], LEAST_MS)))
    text = '\n'.join(turns_report(d, 14))
    assert 'WORTH IT' in text and '**probe_rest**' in text and 'gi/probes' in text
    assert verdict(-0.4, 0.05, 0.15).startswith('WORTH IT') and verdict(0.0, 0.05, 0.15).startswith('NOTHING') and verdict(0.3, 0.1, 0.15).startswith('MORE')
    assert verdict(-0.1, 0.3, 0.15).startswith('CANNOT TELL') and verdict(-0.06, 0.02, 0.15).startswith('LESS, but too little') and verdict(-0.2, 0.1, 0.15).startswith('LESS, and likely')
    os.remove(path)
    print('selftest: fine')


ARGS = {'skip': 15.0}


def main(argv):
    if not argv or argv[0] in ('-h', '--help'):
        print(__doc__)
        return 0
    mode, rest = argv[0], argv[1:]
    if mode == 'selftest':
        selftest()
        return 0
    opts = {'--md': None, '--skip': '15', '--least': '0.01', '--against': None, '--ground': None, '--rows': '14'}
    named = []
    while rest:
        a = rest.pop(0)
        if a in opts:
            opts[a] = rest.pop(0)
        else:
            named.append(a)
    ARGS['skip'] = float(opts['--skip'])
    logs = [p for a in named for p in find(a)]
    if mode not in ('passes', 'turns') or not logs:
        print('nothing to read: ' + (' '.join(named) or 'no log named') if mode in ('passes', 'turns') else __doc__)
        return 2
    out = []
    if mode == 'passes':
        least = float(opts['--least'])
        done = []
        for p in logs:
            d = load(p)
            t = passes_of(d, ARGS['skip'])
            if t:
                done.append((d, t))
            else:
                out += ['## ' + d['run'], '', '`%s`' % p, '', 'NO TIMES of the card in this log%s.' % ('' if d['looks'] else ' (it needs XIAOHU_NATIVE_PC_RENDER_TIMES=3)'), '']
        if len(done) > 1:
            out += all_runs_table(done, least) + ['']
        for d, t in done:
            out += passes_table(d, t, least) + ['']
        if opts['--against']:
            olds = find(opts['--against'])
            old = load(olds[0]) if olds else None
            po = passes_of(old, ARGS['skip']) if old else None
            if not po:
                out += ['NOTHING TO HOLD AGAINST: no times of the card in ' + opts['--against'], '']
            for d, t in done if po else []:
                out += against_table(d, t, old, po) + ['']
    else:
        grounds = find(opts['--ground']) if opts['--ground'] else []
        ground = load(grounds[0]) if grounds else None
        for p in logs:
            out += turns_report(load(p), int(opts['--rows']), ground) + ['']
    text = '\n'.join(out)
    if opts['--md']:
        open(opts['--md'], 'w', encoding='utf-8').write(text + '\n')
        print('written: %s (%d lines)' % (opts['--md'], len(out)))
    else:
        sys.stdout.reconfigure(encoding='utf-8', errors='replace')
        print(text)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
