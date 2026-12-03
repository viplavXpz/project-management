// Samples the proof stack every 5 s into out/<run>/samples.jsonl: docker stats of every container,
// OOM and restart state, the job queue, disk use; and keeps `docker events` (oom, die, kill, restart)
// in events.jsonl.   Used by load.mjs; also runnable alone: node monitor.mjs <run-dir> <seconds>
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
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
	// The VM's own numbers, shared by every container: CPU ticks of vCPU 0 and 1 (user, system, iowait, steal), load, memory, dirty pages.
	let vm = null;
	try {
		const o = run('docker', ['exec', name('postgres'), 'sh', '-c', 'grep -E "^cpu[01] " /proc/stat; cat /proc/loadavg; grep -E "^(MemAvailable|Dirty|Writeback|SwapFree|SwapTotal):" /proc/meminfo'], { ok: true }).stdout.split('\n');
		const ticks = (l) => { const v = l.trim().split(/\s+/).slice(1).map(Number); return { user: v[0] + v[1], system: v[2] + v[5] + v[6], idle: v[3], iowait: v[4], steal: v[7] ?? 0 }; };
		const kb = (k) => +(o.find((l) => l.startsWith(k + ':'))?.match(/(\d+)/)?.[1] ?? NaN) / 1024;
		vm = { cpu0: ticks(o[0]), cpu1: ticks(o[1]), load1: +o[2].split(' ')[0], memAvailMiB: +kb('MemAvailable').toFixed(0), dirtyMiB: +kb('Dirty').toFixed(0), writebackMiB: +kb('Writeback').toFixed(0), swapUsedMiB: +(kb('SwapTotal') - kb('SwapFree')).toFixed(0) };
	} catch { /* no /proc/stat */ }
	return { t, stats, state, queue, disk, vm };
}

/**
 * The sampler runs as a CHILD PROCESS: docker stats and docker exec are synchronous calls that take
 * seconds, and inside the load generator they would freeze its event loop and show up as 4-5 s
 * "latency" in every request that was in flight (seen in the first dry runs).
 */
export function startMonitor(dir) {
	fs.mkdirSync(dir, { recursive: true });
	const child = spawn(process.execPath, [fileURLToPath(import.meta.url), dir], { stdio: ['pipe', 'inherit', 'inherit'] });
	return async () => { child.stdin.end(); await new Promise((r) => child.on('exit', r)); };
}

async function main(dir, every = 5000) {
	fs.mkdirSync(dir, { recursive: true });
	const samples = fs.createWriteStream(path.join(dir, 'samples.jsonl')), events = fs.createWriteStream(path.join(dir, 'events.jsonl'));
	const ev = spawn('docker', ['events', '--filter', `label=com.docker.compose.project=${PROJECT}`, '--filter', 'event=oom', '--filter', 'event=die', '--filter', 'event=kill', '--filter', 'event=restart', '--filter', 'event=health_status', '--format', '{{json .}}'], { stdio: ['ignore', 'pipe', 'ignore'] });
	ev.stdout.pipe(events);
	let on = true;
	process.stdin.resume();
	process.stdin.on('end', () => { on = false; });
	while (on) {
		const s0 = Date.now();
		try { samples.write(JSON.stringify(sample()) + '\n'); } catch (e) { samples.write(JSON.stringify({ t: new Date().toISOString(), error: String(e.message).slice(0, 200) }) + '\n'); }
		for (let w = Math.max(200, every - (Date.now() - s0)); w > 0 && on; w -= 200) await sleep(200);
	}
	ev.kill(); samples.end(); events.end();
	await sleep(300);
}
if (process.argv[1] === fileURLToPath(import.meta.url) && process.argv[2]) await main(path.resolve(process.argv[2]));
