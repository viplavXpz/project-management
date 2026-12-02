// Shared by start.mjs, reset.mjs, stop.mjs, build.mjs and the world: compose, SQL, storage, HTTP.
import fs from 'node:fs';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, createHmac } from 'node:crypto';
import { fileURLToPath } from 'node:url';

export const here = path.dirname(fileURLToPath(import.meta.url));
export const repo = path.resolve(here, '../..');
/** The working folder beside the repository: media, secrets, logs (not in git). */
export const work = path.resolve(process.env.DEMO_DIR ?? path.join(repo, '../demo'));
export const ORIGIN = 'http://localhost:8088';
export const secretsFile = path.join(work, 'secrets.env');
export const secrets = () => Object.fromEntries(fs.readFileSync(secretsFile, 'utf8').split(/\r?\n/).filter((l) => /^\w+=/.test(l)).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const say = (t) => console.log(`  ${t}`);

/** A command that must work; its output is shown only when it does not. */
export function run(cmd, args, { input, quiet = true, ok = false } = {}) {
	const r = spawnSync(cmd, args, { input, encoding: 'utf8', maxBuffer: 1 << 28, stdio: [input === undefined ? 'ignore' : 'pipe', quiet ? 'pipe' : 'inherit', quiet ? 'pipe' : 'inherit'], windowsHide: true });
	if (r.error) throw r.error;
	if (r.status !== 0 && !ok) throw new Error(`${cmd} ${args.slice(0, 8).join(' ')} failed:\n${(r.stderr || r.stdout || '').trim().slice(-3000)}`);
	return r;
}
const base = () => ['compose', '-p', 'xperienz-demo', '--env-file', secretsFile, '-f', path.join(here, 'docker-compose.yml')];
export const compose = (args, o) => run('docker', [...base(), ...args], o);

/** SQL as the superuser of the demo's own Postgres container. */
export function sql(text, db = 'xperienz') {
	return run('docker', ['exec', '-i', 'xperienz-demo-postgres', 'psql', '-X', '-q', '-At', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', db], { input: text }).stdout.trim();
}
export const quote = (s) => `'${String(s).replaceAll("'", "''")}'`;
export const garage = (args, o) => run('docker', ['exec', 'xperienz-demo-garage', '/garage', ...args], o);

/** Puts a file into the capture volume (messages.jsonl, status.json), which Caddy shows to the door. */
export const putCapture = (name, text) => run('docker', ['exec', '-i', 'xperienz-demo-api', 'sh', '-c', `cat > /capture/${name}`], { input: text });

/** Docker Desktop may still be starting after a reboot. */
export async function dockerReady(secs = 180) {
	for (let i = 0; i < secs / 3; i++) {
		if (spawnSync('docker', ['info'], { stdio: 'ignore', windowsHide: true }).status === 0) return;
		if (i === 0) say('Waiting for Docker Desktop. If it is not running, please start it.');
		await sleep(3000);
	}
	throw new Error('Docker Desktop is not running. Start it, wait until it says "running", then try again.');
}
export const SERVICES = ['postgres', 'garage', 'api', 'notifier', 'watchdog', 'web', 'worker-general', 'worker-video', 'render', 'caddy'];
export async function healthy(secs = 150, names = SERVICES) {
	const end = Date.now() + secs * 1000;
	for (;;) {
		const out = run('docker', ['inspect', '--format', '{{.Name}} {{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}healthy{{end}}', ...names.map((s) => `xperienz-demo-${s}`)], { ok: true }).stdout;
		const bad = names.filter((s) => !out.includes(`/xperienz-demo-${s} running healthy`));
		if (!bad.length) { const r = await fetch(ORIGIN + '/sign-in').catch(() => null); if (r?.ok) return; }
		if (Date.now() > end) throw new Error(`Not ready: ${bad.join(', ') || 'the site'}. See: docker logs xperienz-demo-${bad[0] ?? 'caddy'}`);
		await sleep(1500);
	}
}

/** One signed S3 request to the demo's Garage (through Caddy; the host is part of the signature). */
export async function s3(method, p, { query = {}, headers = {}, body } = {}) {
	const { S3_KEY_ID: id, S3_SECRET: key } = secrets();
	const enc = (s) => encodeURIComponent(s).replace(/[!'()*]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
	const uri = p.split('/').map(enc).join('/'), qs = Object.keys(query).sort().map((k) => `${enc(k)}=${enc(query[k])}`).join('&');
	const t = new Date().toISOString().replace(/[-:]|\.\d{3}/g, ''), d = t.slice(0, 8), h = { host: 'localhost:8088', 'x-amz-date': t, 'x-amz-content-sha256': 'UNSIGNED-PAYLOAD', ...headers };
	const names = Object.keys(h).sort(), signed = names.join(';'), sha = (s) => createHash('sha256').update(s).digest('hex'), mac = (k, s) => createHmac('sha256', k).update(s).digest();
	const canon = [method, uri, qs, ...names.map((n) => `${n}:${h[n]}`), '', signed, 'UNSIGNED-PAYLOAD'].join('\n'), scope = `${d}/garage/s3/aws4_request`;
	const sig = createHmac('sha256', mac(mac(mac(mac('AWS4' + key, d), 'garage'), 's3'), 'aws4_request')).update(['AWS4-HMAC-SHA256', t, scope, sha(canon)].join('\n')).digest('hex');
	const { host: _, ...send } = h;
	return fetch(`${ORIGIN}${uri}${qs ? '?' + qs : ''}`, { method, body, headers: { ...send, authorization: `AWS4-HMAC-SHA256 Credential=${id}/${scope}, SignedHeaders=${signed}, Signature=${sig}` } });
}
export async function objects(bucket) {
	const out = new Map();
	for (let token; ;) {
		const r = await s3('GET', `/${bucket}`, { query: { 'list-type': '2', ...(token ? { 'continuation-token': token } : {}) } });
		const x = await r.text();
		if (!r.ok) throw new Error(`list ${bucket}: ${x.slice(0, 300)}`);
		for (const m of x.matchAll(/<Contents>.*?<Key>(.*?)<\/Key>.*?<Size>(\d+)<\/Size>.*?<\/Contents>/gs)) out.set(m[1].replaceAll('&amp;', '&'), Number(m[2]));
		token = /<NextContinuationToken>(.*?)<\/NextContinuationToken>/s.exec(x)?.[1];
		if (!token) return out;
	}
}
/** Make `to` hold exactly what `from` holds. Both are the demo's own buckets. */
export async function mirror(from, to) {
	const [a, b] = [await objects(from), await objects(to)];
	const jobs = [...[...a].filter(([k, n]) => b.get(k) !== n).map(([k]) => () => s3('PUT', `/${to}/${k}`, { headers: { 'x-amz-copy-source': `/${from}/${k}` } })), ...[...b.keys()].filter((k) => !a.has(k)).map((k) => () => s3('DELETE', `/${to}/${k}`))];
	const n = jobs.length;
	await Promise.all(Array.from({ length: 8 }, async () => { for (let j; (j = jobs.pop()); ) { const r = await j(); if (!r.ok) throw new Error(`${to}: ${r.status} ${(await r.text()).slice(0, 200)}`); await r.arrayBuffer(); } }));
	return n;
}
export const today = () => new Date(Date.now() + 330 * 60000).toISOString().slice(0, 10);
