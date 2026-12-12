import { Mnemopi } from "@oh-my-pi/pi-mnemopi";
import { statSync, rmSync, mkdirSync } from "node:fs";
import data from "./data/dataset.json";

const mode = process.argv[2] ?? "fts";
const dir = `/tmp/ompstudy/run-${mode}`;
rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });
const dbPath = `${dir}/m.db`;

const opts: Record<string, unknown> = { dbPath, bank: "bench" };
if (mode === "fts") opts.noEmbeddings = true;
if (mode === "small") opts.embeddingModel = "BAAI/bge-small-en-v1.5";
if (mode === "base") opts.embeddingModel = "BAAI/bge-base-en-v1.5";
if (mode === "polyfts") { opts.noEmbeddings = true; opts.polyphonicRecall = true; }
if (mode === "polysmall") { opts.embeddingModel = "BAAI/bge-small-en-v1.5"; opts.polyphonicRecall = true; }
 if (mode === "polybase") { opts.embeddingModel = "BAAI/bge-base-en-v1.5"; opts.polyphonicRecall = true; }

const rss = () => Math.round(process.memoryUsage().rss / 1e6);
const rss0 = rss();
const t0 = performance.now();
const m = new Mnemopi(opts as any);
const idOf = new Map<string, string>(); // memory id -> fact id
const all = [
  ...data.facts.map(f => ({ fid: f.id, text: f.text })),
  ...data.distractors.map((t, i) => ({ fid: `D${i}`, text: t })),
];
// deterministic shuffle so distractors interleave
all.sort((a, b) => (a.fid < b.fid ? 1 : -1));
for (const f of all) {
  const id = m.remember(f.text, { source: "bench", importance: 0.75, veracity: "stated" } as any);
  idOf.set(id, f.fid);
}
const tIngest = performance.now() - t0;
await m.flushExtractions();
// wait until all embeddings exist (async scheduleEmbedding)
let waited = 0;
if (mode !== "fts" && mode !== "polyfts") {
  for (;;) {
    const n = (m.db.query("select count(*) c from memory_embeddings").get() as any).c;
    if (n >= all.length) break;
    await Bun.sleep(200); waited += 200;
    if (waited > 180000) { console.error("embedding timeout, have", n); break; }
  }
}
const tReady = performance.now() - t0;

let h1 = 0, h3 = 0, h8 = 0, mrr = 0;
const byKind: Record<string, { n: number; h1: number; h3: number; h8: number }> = {};
const lat: number[] = [];
const misses: string[] = [];
for (const q of data.queries) {
  const s = performance.now();
  const res = process.env.API === "plain" ? await m.recall(q.q, 8) : await m.recallEnhanced(q.q, 8, { includeFacts: true } as any);
  lat.push(performance.now() - s);
  const ranks = res.map(r => idOf.get((r as any).id) ?? "?");
  const rank = ranks.indexOf(q.e);
  const k = (byKind[q.kind] ??= { n: 0, h1: 0, h3: 0, h8: 0 });
  k.n++;
  if (rank === 0) { h1++; k.h1++; }
  if (rank >= 0 && rank < 3) { h3++; k.h3++; }
  if (rank >= 0 && rank < 8) { h8++; k.h8++; mrr += 1 / (rank + 1); } else misses.push(`${q.e}:${q.q}`);
}
lat.sort((a, b) => a - b);
const N = data.queries.length;
const p = (x: number) => lat[Math.min(lat.length - 1, Math.floor(x * lat.length))].toFixed(1);
const size = statSync(dbPath).size + (() => { try { return statSync(dbPath + "-wal").size; } catch { return 0; } })();
console.log(JSON.stringify({
  mode, N, hit1: +(h1 / N).toFixed(3), hit3: +(h3 / N).toFixed(3), hit8: +(h8 / N).toFixed(3), mrr: +(mrr / N).toFixed(3),
  byKind: Object.fromEntries(Object.entries(byKind).map(([k, v]) => [k, { n: v.n, hit1: +(v.h1 / v.n).toFixed(2), hit3: +(v.h3 / v.n).toFixed(2), hit8: +(v.h8 / v.n).toFixed(2) }])),
  recallMs: { p50: p(0.5), p95: p(0.95), max: lat[lat.length - 1].toFixed(1) },
  ingestMsSync: Math.round(tIngest), readyMs: Math.round(tReady), dbBytes: size, rssDeltaMB: rss() - rss0, rssMB: rss(),
  misses: misses.slice(0, 12),
}, null, 1));
m.close();
process.exit(0);
