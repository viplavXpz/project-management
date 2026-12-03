// The load run: 20 people browse pages, read projects, write comments, stream video ranges and
// keep live updates open, while the heavy files of the small-server proof are uploaded so that
// every worker is busy. Writes out/<label>/summary.{json,md}, samples.jsonl and events.jsonl.
//   node deploy/load/load.mjs [--minutes 10] [--people 20] [--label name] [--no-media] [--drain 45]
//   --no-media: the baseline (people only).  --drain N: after the run wait up to N minutes for the jobs.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import https from 'node:https';
import http from 'node:http';
import { Person, upload, sql, quote, sleep, say, out, mediaDir, demoMedia, name, run } from './lib.mjs';
import { startMonitor } from './monitor.mjs';

const arg = (k, d) => { const i = process.argv.indexOf('--' + k); return i < 0 ? d : (process.argv[i + 1]?.startsWith('--') || process.argv[i + 1] === undefined ? true : process.argv[i + 1]); };
const MINUTES = +arg('minutes', 10), PEOPLE = +arg('people', 20), LABEL = String(arg('label', 'run-' + new Date().toISOString().replace(/[-:T]/g, '').slice(0, 12))), MEDIA = !arg('no-media', false), DRAIN = +arg('drain', 0);
const dir = path.join(out, LABEL);
fs.mkdirSync(dir, { recursive: true });
const world = JSON.parse(fs.readFileSync(path.join(out, 'world.json'), 'utf8'));

// ---- Measurements
const lat = {}, errors = {}, counts = {};
let reqLog = null;
const rec = (cat, ms, ok, what) => {
	reqLog?.write(JSON.stringify({ t: Date.now(), cat, ms: +ms.toFixed(1), ok }) + '\n');
	(lat[cat] ??= []).push(ms);
	counts[cat] = (counts[cat] ?? 0) + 1;
	if (!ok) { const e = (errors[cat] ??= { n: 0, samples: [] }); e.n++; if (e.samples.length < 8 && !e.samples.includes(what)) e.samples.push(what); }
};
const pct = (a, p) => { if (!a?.length) return null; const s = [...a].sort((x, y) => x - y); return +s[Math.min(s.length - 1, Math.ceil((p / 100) * s.length) - 1)].toFixed(1); };
const gunzip = (r) => (r.headers['content-encoding'] === 'gzip' ? zlib.gunzipSync(r.body) : r.body);

// ---- A virtual person
// The seed keeps what it knew when it ended: read the item kinds again.
{
	const lena = await new Person('lena@xperienz.example', 'Lena').signIn();
	for (const pr of world.projects) for (const v of pr.versions) { const d = await lena.get(`/api/projects/${pr.id}/versions/${v.id}`); v.items = d.items.map((i) => ({ id: i.id, slot: i.slot_name, file_id: i.file?.id, kind: i.file?.media_kind })); }
}
const people = world.people.slice(0, PEOPLE).map((w) => Object.assign(new Person(w.email, w.name), { staff: w.staff }));
let stop = false;
const t0 = Date.now(), endAt = t0 + MINUTES * 60000;
const rnd = (a) => a[Math.floor(Math.random() * a.length)];

async function timed(cat, p, method, url, body, headers) {
	try {
		const r = await p.raw(method, url, body, { headers });
		const ok = r.status < 400 || r.status === 304;
		rec(cat, r.ms, ok, `${method} ${url.replace(/[0-9a-f-]{36}/g, ':id')} -> ${r.status}${ok ? '' : ' ' + gunzip(r).toString('utf8').slice(0, 100)}`);
		return r;
	} catch (e) { rec(cat, 60000, false, `${method} ${url.replace(/[0-9a-f-]{36}/g, ':id')} -> ${e.message}`); return null; }
}

function templatesFor(p) {
	const pr = rnd(p.mine.length ? p.mine : world.projects), v = rnd(pr.versions);
	return { pr, v, pages: PAGES(pr, v).filter((u) => p.ok.has(norm(u))), apis: APIS(pr, v).filter((u) => p.ok.has(norm(u))) };
}

/** The projects this person can open, and which page/API templates answer 200 for them (the rest is not theirs and is listed in the report). */
const skipped = new Set();
const PAGES = (x, v) => ['/', '/projects', '/my-work', '/notifications', '/schedule', `/projects/${x.id}`, `/projects/${x.id}/versions/${v.id}`, `/projects/${x.id}/files`, `/projects/${x.id}/history`];
const APIS = (x, v) => ['/api/me', '/api/me/home', '/api/me/notices', '/api/me/notices/unread', '/api/projects', '/api/projects/counters', '/api/schedule', `/api/projects/${x.id}`, `/api/projects/${x.id}/plan`, `/api/projects/${x.id}/versions`, `/api/projects/${x.id}/versions/${v.id}`, `/api/projects/${x.id}/versions/${v.id}/comments`, `/api/projects/${x.id}/overview`];
const norm = (u) => u.replace(/[0-9a-f-]{36}/g, ':id');
async function usable(p) {
	p.ok = new Set(); p.mine = [];
	for (const x of world.projects) {
		const r = await p.raw('GET', `/api/projects/${x.id}`).catch(() => null);
		if (r?.status === 200) p.mine.push(x);
	}
	const probe = p.mine[0] ?? world.projects[0], v = probe.versions[0];
	for (const u of [...PAGES(probe, v), ...APIS(probe, v)]) {
		const r = await p.raw('GET', u).catch(() => null);
		if (r && r.status < 400) p.ok.add(norm(u)); else skipped.add(`${p.staff ? 'staff' : 'client'} ${norm(u)} -> ${r?.status}`);
	}
}

async function assets(p, html) {
	// The first page of a visit loads its scripts and styles (a browser caches them afterwards).
	const urls = [...new Set([...html.matchAll(/(?:href|src)="(\/_app\/immutable\/[^"]+\.(?:js|css))"/g)].map((m) => m[1]))].slice(0, 25);
	await Promise.all(urls.map((u) => timed('asset', p, 'GET', u)));
}

async function playback(p, pr, v) {
	const it = rnd(v.items.filter((i) => i.kind === 'video'));
	if (!it?.file_id) return false;
	const m = await timed('api', p, 'GET', `/api/projects/${pr.id}/files/${it.file_id}/media`);
	if (!m || m.status !== 200) return true;
	let j; try { j = JSON.parse(gunzip(m).toString('utf8')); } catch { return true; }
	const url = (function find(o) { if (!o || typeof o !== 'object') return null; for (const [k, x] of Object.entries(o)) { if (typeof x === 'string' && /^https?:\/\//.test(x) && /(proxy|1080|720|video|playback|url)/i.test(k + x.slice(-40))) return x; const f = find(x); if (f) return f; } return null; })(j);
	if (!url) return true;
	// A player reads the start, then sequential 1 MiB ranges, then jumps.
	const total = 24 * 1048576;
	for (let i = 0; i < 6 && !stop; i++) {
		const a = i === 4 ? Math.floor(Math.random() * total) : i * 1048576, b = a + 1048575;
		const s = performance.now();
		try {
			const r = await new Promise((res, rej) => { const u = new URL(url); const q = (u.protocol === 'https:' ? https : http).get(u, { headers: { range: `bytes=${a}-${b}` }, timeout: 30000 }, (x) => { let n = 0; x.on('data', (c) => (n += c.length)); x.on('end', () => res({ status: x.statusCode, n })); x.on('error', rej); }); q.on('error', rej); q.on('timeout', () => q.destroy(new Error('timeout'))); });
			rec('media-range', performance.now() - s, r.status === 206 || r.status === 200 || r.status === 416, `range -> ${r.status}`);
		} catch (e) { rec('media-range', 30000, false, `range -> ${e.message}`); }
		await sleep(400 + Math.random() * 600);
	}
	return true;
}

async function comment(p, pr, v) {
	const items = v.items.filter((i) => i.id);
	if (!items.length || p.staff) return;
	const it = rnd(items);
	{
		const kind = it.kind, frame = Math.floor(Math.random() * 60);
		const anchor = kind === 'image' && Math.random() < 0.5 ? { kind: 'point', x: +(Math.random() * 0.9).toFixed(2), y: +(Math.random() * 0.9).toFixed(2) } : { kind: 'whole' };
		await timed('api-write', p, 'POST', `/api/projects/${pr.id}/versions/${v.id}/comments`, { item_id: it.id, body: `Load test remark ${Math.random().toString(36).slice(2, 8)}: could the highlight be a little softer here?`, anchor: kind === 'video' ? { ...anchor, frame } : anchor });
	}
}

async function live(p) {
	// One stream per person, kept open; a drop counts as an error and the person reconnects at once.
	while (!stop) {
		const s = performance.now();
		await new Promise((res) => {
			let first = false, events = 0;
			const req = https.request({ host: '127.0.0.1', port: 8099, servername: 'localhost', path: '/api/live', method: 'GET', agent: false, rejectUnauthorized: false, headers: { host: 'localhost:8099', accept: 'text/event-stream', cookie: p.cookie, origin: 'https://localhost:8099' } }, (r) => {
				if (r.statusCode !== 200) { rec('live-connect', performance.now() - s, false, `live -> ${r.statusCode}`); r.resume(); return res(); }
				r.on('data', (c) => { if (!first) { first = true; rec('live-connect', performance.now() - s, true); } events += (c.toString().match(/^event:/gm) ?? []).length; counts.liveEvents = (counts.liveEvents ?? 0) + (c.toString().match(/^event:/gm) ?? []).length; });
				r.on('end', () => { if (!stop) rec('live-drop', 0, false, 'live stream ended'); res(); });
				r.on('error', () => res());
				p.liveClose = () => req.destroy();
			});
			req.on('error', (e) => { if (!stop) rec('live-connect', performance.now() - s, false, `live -> ${e.message}`); res(); });
			req.end();
		});
		if (!stop) await sleep(1000);
	}
}

async function person(p, i) {
	await sleep(i * 700);
	p.agent.destroy; // fresh pool per run
	const first = await timed('page', p, 'GET', '/');
	if (first) await assets(p, gunzip(first).toString('utf8'));
	while (!stop) {
		const { pr, v, pages, apis } = templatesFor(p);
		const roll = Math.random();
		if (roll < 0.34) { const u = rnd(pages); if (u) await timed('page', p, 'GET', u, undefined, { accept: 'text/html', 'sec-fetch-dest': 'document' }); }
		else if (roll < 0.74) { const u = rnd(apis); if (u) await timed('api', p, 'GET', u); }
		else if (roll < 0.86) await comment(p, pr, v);
		else await playback(p, pr, v);
		await sleep(800 + Math.random() * 2700);
	}
}

// ---- The heavy media (the artists upload while everyone works)
const heavy = [];
async function heavyUploads() {
	const need = ['prores4k.mov', 'exr8k.exr', 'heavy.glb'].filter((f) => !fs.existsSync(path.join(mediaDir, f)));
	if (need.length) throw new Error(`Missing ${need.join(', ')} in ${mediaDir}: run node deploy/load/make-media.mjs`);
	const staff = { arjun: people.find((x) => x.email.startsWith('arjun')), meera: people.find((x) => x.email.startsWith('meera')), nina: people.find((x) => x.email.startsWith('nina')), lena: people.find((x) => x.email.startsWith('lena')) };
	const [a, b, c, d, e] = world.projects;
	const newVersion = async (by, pr, kind = 'review') => { const l = await by.get(`/api/projects/${pr.id}/milestones`); const list = Array.isArray(l) ? l : l.milestones ?? l.items ?? []; const mid = (list.find((x) => x.kind === 'review' && /Hero/.test(x.name)) ?? list.find((x) => x.kind === 'review')).id; return (await by.post(`/api/projects/${pr.id}/versions`, { milestone_id: mid, kind })).id; };
	const jobs = [
		['prores4k.mov (4K ProRes film, 30 s)', staff.arjun, a, { 'Master film': path.join(mediaDir, 'prores4k.mov') }],
		['exr8k.exr (EXR)', staff.meera, b, { 'EXR frame': path.join(mediaDir, 'exr8k.exr') }],
		['12 large JPG photographs', staff.nina, c, Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`Photo ${i + 1}`, path.join(mediaDir, `photo-${String(i + 1).padStart(2, '0')}.jpg`)]))],
		['heavy.glb (720k triangles, 3 textures of 4096)', staff.arjun, d, { 'Heavy model': path.join(mediaDir, 'heavy.glb') }]
	];
	await Promise.all(jobs.map(async ([label, by, pr, files], k) => {
		await sleep(k * 3000);
		const vid = await newVersion(by, pr);
		for (const [slot, file] of Object.entries(files)) {
			const s = Date.now();
			try {
				const u = await upload(by, pr.id, file, { version: vid, slot_name: slot, purpose: 'review' });
				heavy.push({ label, file: path.basename(file), file_id: u.file_id, bytes: u.size, upload_s: +((Date.now() - s) / 1000).toFixed(1), started_ms: s - t0 });
			} catch (e) { heavy.push({ label, file: path.basename(file), error: e.message }); }
		}
	}));
	// The decision PDF (a brief) by the lead.
	try {
		const u = await upload(staff.lena, e.id, path.join(demoMedia, 'halden-brief.pdf'), { purpose: 'brief', note: 'Signed decision' });
		heavy.push({ label: 'decision PDF', file: 'halden-brief.pdf', file_id: u.file_id, bytes: u.size, upload_s: 0 });
	} catch (er) { heavy.push({ label: 'decision PDF', error: er.message }); }
	say(`Heavy uploads sent: ${heavy.filter((h) => !h.error).length} files, ${heavy.filter((h) => h.error).length} errors.`);
}

// ---- Run
say(`Run ${LABEL}: ${PEOPLE} people, ${MINUTES} min, media ${MEDIA ? 'on' : 'off'}.`);
for (const p of people) await p.signIn();
say('Signed in. Checking which pages and API calls each person may use...');
await Promise.all(people.map(usable));
const jobsBefore = sql("select coalesce(max(created_at), '-infinity'), count(*) from app.jobs");
const stopMonitor = startMonitor(dir);
reqLog = fs.createWriteStream(path.join(dir, 'requests.jsonl'));
const started = new Date();
const runs = people.map((p, i) => person(p, i)), lives = people.map((p) => live(p));
let heavyDone = null;
if (MEDIA) { await sleep(20000); heavyDone = heavyUploads().catch((e) => say('heavy uploads failed: ' + e.message)); }
while (Date.now() < endAt) { await sleep(10000); say(`${Math.round((Date.now() - t0) / 1000)} s: ${Object.entries(counts).map(([k, v]) => `${k} ${v}`).join(', ')}`); }
stop = true;
for (const p of people) p.liveClose?.();
await Promise.allSettled([...runs, ...lives]);
const loadEnd = new Date();
await heavyDone;

// ---- Let the jobs finish (monitoring continues), then judge
let drained = null;
if (MEDIA && DRAIN) {
	say(`Waiting up to ${DRAIN} min for the media jobs...`);
	const end = Date.now() + DRAIN * 60000;
	for (;;) {
		const open = +sql("select count(*) from app.jobs where status in ('queued', 'running') and kind <> 'expire_uploads' and kind <> 'gc_objects'");
		if (!open) { drained = true; break; }
		if (Date.now() > end) { drained = false; break; }
		await sleep(10000);
	}
}
await stopMonitor();
reqLog.end();

const samples = fs.readFileSync(path.join(dir, 'samples.jsonl'), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((s) => s.stats);
const events = fs.readFileSync(path.join(dir, 'events.jsonl'), 'utf8').split('\n').filter(Boolean).map((l) => { try { return JSON.parse(l); } catch { return null; } }).filter(Boolean);
const maxOf = (f) => (a) => Math.max(...a.map(f).filter((x) => x != null));
const per = {};
for (const svc of Object.keys(samples[0]?.stats ?? {})) {
	const m = samples.map((s) => s.stats[svc]?.memMiB).filter((x) => x != null), c = samples.map((s) => s.stats[svc]?.cpu).filter((x) => x != null);
	per[svc] = { memMaxMiB: Math.max(...m), memAvgMiB: +(m.reduce((a, b) => a + b, 0) / m.length).toFixed(1), limitMiB: samples.at(-1).stats[svc]?.limitMiB, cpuAvgPct: +(c.reduce((a, b) => a + b, 0) / c.length).toFixed(1), cpuMaxPct: Math.max(...c), restarts: samples.at(-1).state[svc]?.restarts, oomKilled: samples.some((s) => s.state[svc]?.oom) };
}
const jobs = sql(`select kind, status, count(*), coalesce(max(attempts), 0), round(coalesce(max(extract(epoch from finished_at - created_at)), 0)) from app.jobs where created_at >= ${quote(started.toISOString())} group by 1, 2 order by 1, 2`).split('\n').filter(Boolean).map((l) => l.split('|'));
const lost = sql(`select count(*) from app.jobs where status in ('failed', 'dead', 'cancelled') and created_at >= ${quote(started.toISOString())}`);
const retried = sql(`select count(*) from app.jobs where attempts > 1 and created_at >= ${quote(started.toISOString())}`);
const filesBad = sql(`select count(*) from app.files where status in ('failed', 'rejected') and created_at >= ${quote(started.toISOString())}`);
const filesOpen = sql(`select count(*) from app.files where status not in ('ready', 'failed', 'rejected') and created_at >= ${quote(started.toISOString())}`);
// The kernel's own record, since each container started: the memory limit and OOM kills (memory.events; this kernel has no memory.peak).
const kernel = {};
for (const svc of ['postgres', 'api', 'web', 'worker-video', 'worker-general', 'render', 'notifier', 'watchdog', 'caddy']) {
	const o = run('docker', ['exec', name(svc), 'sh', '-c', 'cat /sys/fs/cgroup/memory.max /sys/fs/cgroup/memory.events'], { ok: true }).stdout.split('\n');
	const ev = Object.fromEntries(o.slice(1).filter(Boolean).map((l) => l.split(' ')));
	kernel[svc] = { maxMiB: +(+o[0] / 1048576).toFixed(0), oom: +ev.oom, oomKill: +ev.oom_kill, high: +ev.high };
}
// What this project holds on disk (Docker's own accounting; images are shared by tag, volumes are this stack's).
let df = null;
try { const j = JSON.parse(run('docker', ['system', 'df', '-v', '--format', 'json']).stdout); df = { volumes: (j.Volumes ?? []).filter((v) => String(v.Name).startsWith('xperienz-load_')).map((v) => [v.Name, v.Size]), images: (j.Images ?? []).filter((i) => String(i.Repository).startsWith('xperienz-load/')).map((i) => [i.Repository, i.Tag, i.Size]) }; } catch { /* older docker */ }
const stats = Object.fromEntries(Object.entries(lat).map(([k, a]) => [k, { n: a.length, p50: pct(a, 50), p95: pct(a, 95), p99: pct(a, 99), max: pct(a, 100), errors: errors[k]?.n ?? 0 }]));
const bad = events.filter((e) => ['oom', 'die', 'kill', 'restart'].includes(e.Action) || ['oom', 'die', 'kill', 'restart'].includes(e.status));
const restarts = Object.entries(per).filter(([, v]) => v.restarts).map(([k, v]) => `${k}=${v.restarts}`);
const oom = Object.entries(per).filter(([, v]) => v.oomKilled).map(([k]) => k);
const diskMax = { vmUsedMiB: maxOf((s) => s.disk?.vm?.usedMiB)(samples), scratchVideoMaxMiB: maxOf((s) => s.disk?.['worker-video']?.scratchMiB)(samples), scratchGeneralMaxMiB: maxOf((s) => s.disk?.['worker-general']?.scratchMiB)(samples), pgMaxMiB: maxOf((s) => s.disk?.pgMiB)(samples), garageMaxMiB: maxOf((s) => s.disk?.garageMiB)(samples) };
const verdict = {
	pageP95Under500: stats.page ? stats.page.p95 < 500 : null,
	apiP95Under500: stats.api ? stats.api.p95 < 500 : null,
	apiWriteP95Under500: stats['api-write'] ? stats['api-write'].p95 < 500 : null,
	noOomNoRestart: !oom.length && !restarts.length && !bad.some((e) => /oom|kill/.test(e.Action ?? '')) && Object.values(kernel).every((k) => !k.oomKill),
	noFailedJob: +lost === 0 && +filesBad === 0,
	jobsFinished: MEDIA ? (DRAIN ? drained : +filesOpen === 0) : null
};
const summary = { kernel, df, label: LABEL, started, loadEnd, minutes: MINUTES, people: PEOPLE, media: MEDIA, noisy: 'Other agents use this machine: treat numbers as noisy.', stats, errors, counts, per, jobs, failedJobs: +lost, retriedJobs: +retried, badFiles: +filesBad, openFiles: +filesOpen, heavy, drained, events: bad.slice(0, 20), disk: diskMax, skipped: [...skipped].sort(), verdict };
fs.writeFileSync(path.join(dir, 'summary.json'), JSON.stringify(summary, null, 1));
const row = (k, s) => `| ${k} | ${s.n} | ${s.p50} | ${s.p95} | ${s.p99} | ${s.errors} |`;
fs.writeFileSync(path.join(dir, 'summary.md'), [`# ${LABEL}`, '', `${PEOPLE} people, ${MINUTES} min, media ${MEDIA ? 'on' : 'off'}. Noisy: other agents use this machine.`, '', '| what | requests | p50 ms | p95 ms | p99 ms | errors |', '|---|---|---|---|---|---|', ...Object.entries(stats).map(([k, s]) => row(k, s)), '', '| container | mem max (5 s samples) MiB | limit MiB | cpu avg % | restarts | OOM kills |', '|---|---|---|---|---|---|', ...Object.entries(per).filter(([k]) => kernel[k]).map(([k, v]) => `| ${k} | ${v.memMaxMiB} | ${v.limitMiB} | ${v.cpuAvgPct} | ${v.restarts} | ${kernel[k].oomKill} |`), '', '```json', JSON.stringify({ verdict, jobs, failedJobs: +lost, retriedJobs: +retried, disk: diskMax, errors }, null, 1), '```', ''].join('\n'));
console.log(JSON.stringify({ stats, verdict, failedJobs: +lost, disk: diskMax, restarts, oom }, null, 1));
process.exit(0);
