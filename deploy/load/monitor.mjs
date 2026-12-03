// Samples the proof stack every 5 s into out/<run>/samples.jsonl: docker stats of every container,
// OOM and restart state, the job queue, disk use; and keeps `docker events` (oom, die, kill, restart)
// in events.jsonl.   Used by load.mjs; also runnable alone: node monitor.mjs <run-dir> <seconds>
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { run, sql, name, sleep, PRODUCT, PROJECT } from './lib.mjs';

const ALL = [...PRODUCT, 'garage'];
const mem = (s) => { const m = /([\d.]+)\s*(B|KiB|MiB|GiB)/.exec(s ?? ''); return m ? +(+m[1] * { B: 1 / 1048576, KiB: 1 / 1024, MiB: 1, GiB: 1024 }[m[2]]).toFixed(1) : null; };

export function sample() {
	const t = new Date().toISOString();
	const stats = {};
	const r = run('docker', ['stats', '--no-stream', '--format', '{{json .}}', ...ALL.map((s) => name(s))], { ok: true });
	for (const l of r.stdout.split('\n').filter(Boolean)) {
		try {
			const j = JSON.parse(l), svc = j.Name.slice(PROJECT.length + 1, -2);
			stats[svc] = { cpu: parseFloat(j.CPUPerc), memMiB: mem(j.MemUsage.split('/')[0]), limitMiB: mem(j.MemUsage.split('/')[1]), pids: +j.PIDs, block: j.BlockIO };
		} catch { /* a container that stopped */ }
	}
	const state = {};
	const ins = run('docker', ['inspect', '--format', '{{.Name}}|{{.State.Status}}|{{.State.OOMKilled}}|{{.RestartCount}}|{{.State.ExitCode}}|{{if .State.Health}}{{.State.Health.Status}}{{end}}', ...ALL.map((s) => name(s))], { ok: true }).stdout;
	for (const l of ins.split('\n').filter(Boolean)) { const [n, status, oom, restarts, exit, health] = l.split('|'); state[n.slice(PROJECT.length + 2, -2)] = { status, oom: oom === 'true', restarts: +restarts, exit: +exit, health }; }
	let queue = {}, db = null;
	try {
		queue = Object.fromEntries(sql("select kind || ':' || status, count(*) from app.jobs group by 1 order by 1").split('\n').filter(Boolean).map((l) => l.split('|')).map(([k, n]) => [k, +n]));
		db = +sql('select pg_database_size(current_database()) / 1048576');
	} catch { /* database busy or stopped */ }
	const disk = {};
	for (const w of ['worker-video', 'worker-general']) {
		const o = run('docker', ['exec', name(w), 'sh', '-c', 'du -sm /scratch | cut -f1; df -m /scratch | tail -1'], { ok: true }).stdout.split('\n');
		disk[w] = { scratchMiB: +o[0] || 0 };
		const df = (o[1] ?? '').trim().split(/\s+/); if (df.length >= 4) disk.vm = { sizeMiB: +df[1], usedMiB: +df[2], freeMiB: +df[3] };
	}
	disk.pgMiB = db;
	const g = run('docker', ['exec', name('garage'), 'sh', '-c', 'du -sm /var/lib/garage/data 2>/dev/null | cut -f1'], { ok: true }).stdout.trim();
	disk.garageMiB = +g || null;
	return { t, stats, state, queue, disk };
}

export function startMonitor(dir, every = 5000) {
	fs.mkdirSync(dir, { recursive: true });
	const samples = fs.createWriteStream(path.join(dir, 'samples.jsonl')), events = fs.createWriteStream(path.join(dir, 'events.jsonl'));
	const ev = spawn('docker', ['events', '--filter', `label=com.docker.compose.project=${PROJECT}`, '--filter', 'event=oom', '--filter', 'event=die', '--filter', 'event=kill', '--filter', 'event=restart', '--filter', 'event=health_status', '--format', '{{json .}}'], { stdio: ['ignore', 'pipe', 'ignore'] });
	ev.stdout.pipe(events);
	let on = true;
	const loop = (async () => { while (on) { const s0 = Date.now(); try { samples.write(JSON.stringify(sample()) + '\n'); } catch (e) { samples.write(JSON.stringify({ t: new Date().toISOString(), error: String(e.message).slice(0, 200) }) + '\n'); } await sleep(Math.max(200, every - (Date.now() - s0))); } })();
	return async () => { on = false; await loop; ev.kill(); samples.end(); events.end(); await sleep(200); };
}
if (process.argv[1]?.endsWith('monitor.mjs') && process.argv[2]) {
	const stop = startMonitor(path.resolve(process.argv[2]));
	await sleep(+(process.argv[3] ?? 30) * 1000);
	await stop();
}
