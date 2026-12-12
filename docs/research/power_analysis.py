"""Paired statistics and power analysis for the realm-queen ratchet.

Reads the ratchet's own results.jsonl (one row per case x rep) and answers:
how much of the reported gain is distinguishable from run-to-run noise, what an
unchanged prompt produces (A/A), and how many cases/reps a given effect needs.

Usage: python3 power_analysis.py [--root DIR] [--baseline DIR] [--branch DIR]
Defaults: root ~/code/perso/agent-skills/.omp/ratchet/realm-queen,
baseline op-main, branch op-r2. Pure stdlib, fixed seed.
"""
import argparse
import json
import math
import random
import statistics
from pathlib import Path

def TRAIN(i):
    """The 41 train cases, as in PR #19."""
    return i <= 13 or 101 <= i <= 122 or 201 <= i <= 206



def load(root, d):
    return [json.loads(line) for line in open(Path(root) / d / "results.jsonl")]


def by_case(rows):
    out = {}
    for r in rows:
        out.setdefault(int(r["prompt_id"]), []).append(1 if r["grade"] else 0)
    return {k: (sum(v), len(v)) for k, v in out.items()}


def mcnemar_exact(b, c):
    """Two-sided exact McNemar on discordant counts b, c."""
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    tail = sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n
    return min(1.0, 2 * tail)


def boot_ci(diffs, n=10000, seed=1):
    rng = random.Random(seed)
    m = len(diffs)
    means = sorted(sum(rng.choice(diffs) for _ in range(m)) / m for _ in range(n))
    return means[int(0.025 * n)], means[int(0.975 * n)]


def perm_p(diffs, n=20000, seed=3):
    """Two-sided sign-flip permutation p-value on the mean paired difference."""
    rng = random.Random(seed)
    obs = abs(sum(diffs) / len(diffs))
    hits = sum(1 for _ in range(n) if abs(sum(d if rng.random() < .5 else -d for d in diffs) / len(diffs)) >= obs)
    return (hits + 1) / (n + 1)


def paired(base, branch, sel):
    ids = sorted(i for i in base if sel(i))
    b = c = 0
    diffs = []
    for i in ids:
        pb, nb = base[i]
        qb, nb2 = branch[i]
        rb, rq = pb / nb, qb / nb2
        diffs.append(rq - rb)
        if rb == 1 and rq == 0:
            c += 1
        elif rb == 0 and rq == 1:
            b += 1
    n = len(ids)
    mean = sum(diffs) / n
    sd = statistics.stdev(diffs)
    se = sd / math.sqrt(n)
    lo, hi = boot_ci(diffs)
    return dict(n=n, b=b, c=c, p=mcnemar_exact(b, c), diff=mean, se=se, lo=lo, hi=hi,
                z=mean / se if se else float("inf"), perm=perm_p(diffs),
                changed=sum(1 for d in diffs if d != 0))


def gamma(rng, k):
    """Marsaglia-Tsang; k < 1 via the boost u**(1/k) * Gamma(k+1)."""
    if k < 1:
        return gamma(rng, k + 1) * rng.random() ** (1 / k)
    while True:
        d = k - 1 / 3
        x = rng.gauss(0, 1)
        v = (1 + x / math.sqrt(9 * d)) ** 3
        if v > 0 and math.log(rng.random()) < 0.5 * x * x + d - d * v + d * math.log(v):
            return d * v


def beta(rng, a, b):
    x = gamma(rng, a)
    return x / (x + gamma(rng, b))

def bb_mle(counts):
    """Beta-binomial MLE by grid search over (a, b); counts are (successes, trials)."""
    grid = [0.05 * 1.13 ** i for i in range(60)]
    best = (1.0, 1.0, -1e18)
    for g1 in grid:
        for g2 in grid:
            ll = 0.0
            for k, n in counts:
                ll += math.lgamma(g1 + g2) - math.lgamma(g1) - math.lgamma(g2)
                ll += math.lgamma(g1 + k) + math.lgamma(g2 + n - k) - math.lgamma(g1 + g2 + n)
            if ll > best[2]:
                best = (g1, g2, ll)
    return best[0], best[1]


def power(n, reps, delta, a, b, sims=2000, alpha=0.05, seed=7):
    rng = random.Random(seed)
    rej_mc = rej_z = 0
    for _ in range(sims):
        pb, pt, nb, nt = [], [], 0, 0
        for _ in range(n):
            p = beta(rng, a, b)
            q = min(1.0, p + delta)
            kb = sum(rng.random() < p for _ in range(reps))
            kt = sum(rng.random() < q for _ in range(reps))
            pb.append(kb / reps)
            pt.append(kt / reps)
            if kb == reps and kt < reps:
                nt += 1
            elif kb < reps and kt == reps:
                nb += 1
        if mcnemar_exact(nb, nt) < alpha:
            rej_mc += 1
        d = [y - x for x, y in zip(pb, pt)]
        m = sum(d) / n
        sd = statistics.stdev(d) if n > 1 else 0
        if sd == 0:
            rej_z += 1 if m > 0 else 0
        else:
            z = m / (sd / math.sqrt(n))
            # two-sided normal, 5%: |z| > 1.96
            rej_z += 1 if abs(z) > 1.959964 else 0
    return rej_mc / sims, rej_z / sims


def cost(rows):
    inp = sum(r["usage"]["input_tokens"] for r in rows)
    cache = sum(r["usage"]["cache_read_tokens"] for r in rows)
    out = sum(r["usage"]["output_tokens"] for r in rows)
    usd = inp * 4e-6 + cache * 0.2e-6 + out * 20e-6  # Claude Opus 5.5 list, platform.claude.com/docs/about-claude/pricing
    return inp, cache, out, usd


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=str(Path.home() / "code/perso/agent-skills/.omp/ratchet/realm-queen"))
    ap.add_argument("--baseline", default="op-main")
    ap.add_argument("--branch", default="op-r2")
    a = ap.parse_args()
    base, branch = load(a.root, a.baseline), load(a.root, a.branch)
    bb, cc = by_case(base), by_case(branch)
    print(f"# {a.baseline} vs {a.branch}\n")
    for name, sel in (("train", TRAIN), ("test", lambda i: not TRAIN(i))):
        r = paired(bb, cc, sel)
        print(f"{name:5s} n={r['n']:2d} passes {sum(bb[i][0] for i in bb if sel(i))}/{sum(bb[i][1] for i in bb if sel(i))}"
              f" -> {sum(cc[i][0] for i in cc if sel(i))}/{sum(cc[i][1] for i in cc if sel(i))}"
              f" | 2/2 flips +{r['b']}/-{r['c']} McNemar p={r['p']:.3f}"
              f" | mean rate diff {100*r['diff']:+.1f}pp z={r['z']:.2f} perm p={r['perm']:.3f}"
              f" boot95 [{100*r['lo']:+.1f},{100*r['hi']:+.1f}] cases changed {r['changed']}")
    print("\n## A/A: identical text, rep1 vs rep2")
    for d in (a.baseline, a.branch):
        rows = load(a.root, d)
        for name, sel in (("train", TRAIN), ("test", lambda i: not TRAIN(i))):
            per = {}
            for r in rows:
                if sel(int(r["prompt_id"])):
                    per.setdefault(int(r["prompt_id"]), {})[r["rep"]] = 1 if r["grade"] else 0
            ids = [i for i, x in per.items() if 1 in x and 2 in x]
            g = sum(per[i][2] - per[i][1] for i in ids)
            b = sum(1 for i in ids if per[i][1] == 0 and per[i][2] == 1)
            c = sum(1 for i in ids if per[i][1] == 1 and per[i][2] == 0)
            print(f"{d:8s} {name:5s} cases={len(ids):2d} passes rep1={sum(per[i][1] for i in ids):2d}"
                  f" rep2={sum(per[i][2] for i in ids):2d} delta={g:+d} flips +{b}/-{c}")
    print("\n## Token cost per full 65x2 round (list price, Opus 5.5: $4 in / $0.20 cache / $20 out per MTok)")
    for d in (a.baseline, a.branch):
        inp, cache, out, usd = cost(load(a.root, d))
        print(f"{d:8s} in={inp:6d} cache_read={cache:8d} out={out:6d} usd=${usd:.2f}")
    print("\n## 2/2 binarisation: P(case passes all reps | true pass prob p)")
    for p in (0.5, 0.6, 0.7, 0.8, 0.9, 0.95):
        print(f"p={p:.2f}  R=2 {p**2:.2f}  R=4 {p**4:.2f}  R=8 {p**8:.2f}")
    counts = [(bb[i][0], bb[i][1]) for i in bb]
    ba, bbta = bb_mle(counts)
    m = ba / (ba + bbta)
    v = ba * bbta / ((ba + bbta) ** 2 * (ba + bbta + 1))
    print(f"\n## Case-population model (beta-binomial MLE over 65 cases x 2 reps):"
          f" Beta(a={ba:.2f}, b={bbta:.2f}), mean {m:.3f}, latent var {v:.4f}")
    print(f"   ceiling: {sum(1 for i in bb if bb[i][0] == bb[i][1])}/65 cases already pass every rep,"
          f" so at most {65 - sum(1 for i in bb if bb[i][0] == bb[i][1])} cases can show a gain")
    rng0 = random.Random(5)
    print("## Realised mean shift (clipped at 1) for each nominal delta")
    for delta in (0.03, 0.05, 0.10, 0.15):
        ps = [beta(rng0, ba, bbta) for _ in range(20000)]
        print(f"  nominal {100*delta:2.0f}pp -> realised {100*sum(min(1, p + delta) - p for p in ps)/len(ps):.1f}pp")
    print("## Power (alpha=0.05, two-sided; 2000 sims)")
    print("delta  n   reps  McNemar(2/2)  paired z")
    for delta in (0.05, 0.10, 0.15, 0.20):
        for n in (24, 41, 65, 130):
            for reps in (2, 4, 8):
                pm, pz = power(n, reps, delta, ba, bbta)
                print(f"{100*delta:4.0f}pp {n:3d}  {reps:2d}     {pm:5.2f}         {pz:5.2f}")
    print("\n## Null ratchet: best of 5 no-change rounds, train delta in passes (out of 82)")
    rng = random.Random(11)
    best = []
    for _ in range(2000):
        mx = -999
        for _ in range(5):
            d = 0
            for _ in range(41):
                p = beta(rng, ba, bbta)
                d += sum(rng.random() < p for _ in range(2)) - sum(rng.random() < p for _ in range(2))
            mx = max(mx, d)
        best.append(mx)
    best.sort()
    print(f"  mean {statistics.mean(best):+.1f}, median {best[1000]:+d}, 90th pct {best[1800]:+d},"
          f" P(best >= +3) {sum(1 for x in best if x >= 3)/len(best):.2f},"
          f" P(best >= +7) {sum(1 for x in best if x >= 7)/len(best):.2f}")
    print("\n## Minimum detectable nominal delta at 80% power (paired z)")
    for n, reps in ((41, 2), (65, 2), (130, 2), (130, 8), (440, 2)):
        for step in range(3, 61):
            delta = step / 100
            if power(n, reps, delta, ba, bbta, sims=300)[1] >= 0.8:
                p0 = [beta(rng0, ba, bbta) for _ in range(4000)]
                real = sum(min(1, p + delta) - p for p in p0) / len(p0)
                print(f"n={n:3d} R={reps}: delta {100*delta:.0f}pp nominal, realised {100*real:.1f}pp")
                break
        else:
            print(f"n={n:3d} R={reps}: >60pp nominal")


if __name__ == "__main__":
    main()
