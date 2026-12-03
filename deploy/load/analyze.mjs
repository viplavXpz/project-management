// Latency against what the machine was doing, in 10 s windows:  node deploy/load/analyze.mjs out/<run>
import fs from 'node:fs';
import path from 'node:path';
const dir = path.resolve(process.argv[2]), W = +(process.argv[3] ?? 10) * 1000;
const lines = (f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const reqs = lines('requests.jsonl'), samples = lines('samples.jsonl').filter((s) => s.stats);
const t0 = Math.min(...reqs.map((r) => r.t));
const pct = (a, p) => (a.length ? [...a].sort((x, y) => x - y)[Math.min(a.length - 1, Math.ceil(a.length * p / 100) - 1)] : null);
const win = new Map();
for (const r of reqs) { const k = Math.floor((r.t - t0) / W); const w = win.get(k) ?? { page: [], api: [], write: [] }; (r.cat === 'page' ? w.page : r.cat === 'api' ? w.api : r.cat === 'api-write' ? w.write : []).push(r.ms); win.set(k, w); }
const rows = [];
for (let i = 1; i < samples.length; i++) {
	const a = samples[i - 1], b = samples[i], k = Math.floor((Date.parse(b.t) - t0) / W);
	if (!a.vm || !b.vm) continue;
	const d = (c) => { const x = {}; for (const f of ['user', 'system', 'idle', 'iowait', 'steal']) x[f] = b.vm[c][f] - a.vm[c][f]; const tot = Object.values(x).reduce((p, q) => p + q, 0) || 1; return x; };
	const x = ['cpu0', 'cpu1'].map(d), tot = x.reduce((p, q) => p + Object.values(q).reduce((s, v) => s + v, 0), 0) || 1, sum = (f) => x.reduce((p, q) => p + q[f], 0);
	rows.push({ k, busy: 100 - 100 * sum('idle') / tot, iowait: 100 * sum('iowait') / tot, steal: 100 * sum('steal') / tot, wv: b.stats['worker-video']?.cpu, wg: b.stats['worker-general']?.cpu, rd: b.stats.render?.cpu, pg: b.stats.postgres?.cpu, dirty: b.vm.dirtyMiB, avail: b.vm.memAvailMiB, run: Object.entries(b.queue).filter(([q]) => q.endsWith(':running')).length });
}
console.log('win  page p95/max   api p95/max  write p95 | vcpu0,1 busy% iowait% steal% | video% general% render% pg% | dirtyMiB availMiB running');
for (const [k, w] of [...win].sort((a, b) => a[0] - b[0])) {
	const r = rows.filter((x) => x.k === k), av = (f) => (r.length ? (r.reduce((p, q) => p + (q[f] ?? 0), 0) / r.length).toFixed(0) : '-');
	console.log(`${String(k * W / 1000).padStart(4)}  ${String(pct(w.page, 95)?.toFixed(0)).padStart(5)}/${String(Math.max(0, ...w.page).toFixed(0)).padEnd(5)} ${String(pct(w.api, 95)?.toFixed(0)).padStart(5)}/${String(Math.max(0, ...w.api).toFixed(0)).padEnd(5)} ${String(pct(w.write, 95)?.toFixed(0)).padStart(5)} | ${av('busy').padStart(4)} ${av('iowait').padStart(4)} ${av('steal').padStart(4)} | ${av('wv').padStart(4)} ${av('wg').padStart(4)} ${av('rd').padStart(4)} ${av('pg').padStart(4)} | ${av('dirty').padStart(5)} ${av('avail').padStart(5)} ${av('run')}`);
}
