// Stand-in for Overlord's built-in memory (crates/overlord/src/memory/query.rs + recall.rs): FTS5 bm25 over OR-prefix tokens + cosine KNN (floor 0.5, bge-small) fused by RRF k=60. No reranker.
import { Database } from "bun:sqlite";
import { embed } from "@oh-my-pi/pi-mnemopi";
import data from "./data/dataset.json";
const PREFIX = "Represent this sentence for searching relevant passages: ";
const docs = [...data.facts.map(f => ({ id: f.id, text: f.text })), ...data.distractors.map((t, i) => ({ id: `D${i}`, text: t }))];
const db = new Database(":memory:");
db.run(`create virtual table fts using fts5(text, tokenize="unicode61 remove_diacritics 2")`);
const t0 = performance.now();
docs.forEach((d, i) => db.run("insert into fts(rowid,text) values (?,?)", [i + 1, d.text]));
const norm = (v: number[]) => { const n = Math.hypot(...v) || 1; return v.map(x => x / n); };
const dv = (await embed(docs.map(d => d.text), "document"))!;
const vecs = (dv as any).vectors ?? (dv as any);
const D = Array.from(vecs as any[]).map((v: any) => norm(Array.from(v)));
const ready = performance.now() - t0;
const tokens = (q: string) => [...new Set(q.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [])].filter(t => t.length >= 3).slice(0, 32);
const expr = (q: string) => { const t = tokens(q); return t.length ? t.map(x => `"${x}"${x.length >= 4 ? "*" : ""}`).join(" OR ") : null; };
const rank = (qv: number[] | null, q: string) => {
  const e = expr(q);
  const lex = e ? (db.query("select rowid r from fts where fts match ? order by bm25(fts) limit 50").all(e) as any[]).map(r => r.r - 1) : [];
  const vec = qv ? D.map((v, i) => [i, v.reduce((s, x, k) => s + x * qv[k], 0)] as [number, number]).filter(([, c]) => c >= 0.5).sort((a, b) => b[1] - a[1]).slice(0, 50).map(([i]) => i) : [];
  const sc = new Map<number, number>();
  lex.forEach((i, r) => sc.set(i, (sc.get(i) ?? 0) + 1 / (60 + r + 1)));
  vec.forEach((i, r) => sc.set(i, (sc.get(i) ?? 0) + 1 / (60 + r + 1)));
  return [...sc.entries()].sort((a, b) => b[1] - a[1] || a[0] - b[0]).map(([i]) => docs[i].id);
};
const cosFloor = Number(process.env.FLOOR ?? 0.5);
let h1 = 0, h3 = 0, h8 = 0, mrr = 0; const lat: number[] = []; const kinds: any = {}; const misses: string[] = [];
for (const q of data.queries) {
  const s = performance.now();
  const qe = (await embed([PREFIX + q.q], "query"))!; const qv = norm(Array.from(((qe as any).vectors ?? qe)[0]));
  const r = rank(qv, q.q).slice(0, 8);
  lat.push(performance.now() - s);
  const k = (kinds[q.kind] ??= { n: 0, h1: 0, h3: 0, h8: 0 }); k.n++;
  const p = r.indexOf(q.e);
  if (p === 0) { h1++; k.h1++; } if (p >= 0 && p < 3) { h3++; k.h3++; } if (p >= 0) { h8++; k.h8++; mrr += 1 / (p + 1); } else misses.push(q.e + ":" + q.q);
}
lat.sort((a, b) => a - b); const N = data.queries.length;
console.log(JSON.stringify({ mode: "rrf-like", hit1: +(h1 / N).toFixed(3), hit3: +(h3 / N).toFixed(3), hit8: +(h8 / N).toFixed(3), mrr: +(mrr / N).toFixed(3), byKind: Object.fromEntries(Object.entries(kinds).map(([k, v]: any) => [k, { hit1: +(v.h1 / v.n).toFixed(2), hit3: +(v.h3 / v.n).toFixed(2), hit8: +(v.h8 / v.n).toFixed(2) }])), p50: lat[Math.floor(N / 2)].toFixed(1), readyMs: Math.round(ready), rssMB: Math.round(process.memoryUsage().rss / 1e6), misses }));
process.exit(0);
