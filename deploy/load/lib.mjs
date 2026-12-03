// Shared by start.mjs, seed.mjs, load.mjs and monitor.mjs: compose, SQL, storage, and the HTTPS
// client of the proof stack `xperienz-load` (see docker-compose.load.yml).
import fs from 'node:fs';
import path from 'node:path';
import https from 'node:https';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const here = path.dirname(fileURLToPath(import.meta.url));
export const repo = path.resolve(here, '../..');
export const PROJECT = 'xperienz-load';
export const HOST = 'localhost:8099';
export const ORIGIN = `https://${HOST}`;
export const out = path.join(here, 'out');
/** Big generated media, outside the repository (LOAD_MEDIA to change). */
export const mediaDir = path.resolve(process.env.LOAD_MEDIA ?? path.join(repo, '../load-media'));
/** The demo's sample files, read only. */
export const demoMedia = path.resolve(process.env.DEMO_MEDIA ?? path.join(repo, '../demo/media'));
export const secretsFile = path.join(here, '.secrets.env');
export const secrets = () => Object.fromEntries(fs.readFileSync(secretsFile, 'utf8').split(/\r?\n/).filter((l) => /^\w+=/.test(l)).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const say = (t) => console.log(`${new Date().toISOString().slice(11, 19)}  ${t}`);
export const name = (service, n = 1) => `${PROJECT}-${service}-${n}`;
export const PRODUCT = ['postgres', 'api', 'web', 'worker-video', 'worker-general', 'render', 'notifier', 'watchdog', 'caddy'];

// The harness belongs on this machine's own Docker: never on a server somebody's shell points at.
for (const k of ['DOCKER_HOST', 'DOCKER_CONTEXT']) if (process.env[k]) throw new Error(`${k} is set: unset it first. The load test runs only on this machine's own Docker.`);
/** What Docker needs of the shell, and nothing else: a variable of the shell would win over the secrets file in Compose. */
const ENV = Object.fromEntries(Object.entries(process.env).filter(([k]) => /^(path|pathext|comspec|systemroot|systemdrive|windir|temp|tmp|tmpdir|home|homedrive|homepath|userprofile|username|user|appdata|localappdata|programdata|programfiles.*|docker_config|lang)$/i.test(k)));

export function run(cmd, args, { input, ok = false, maxBuffer = 1 << 28 } = {}) {
	const r = spawnSync(cmd, args, { input, env: ENV, encoding: 'utf8', maxBuffer, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
	if (r.error) throw r.error;
	if (r.status !== 0 && !ok) throw new Error(`${cmd} ${args.slice(0, 10).join(' ')} failed:\n${(r.stderr || r.stdout || '').trim().slice(-3000)}`);
	return r;
}
export const compose = (args, o) => run('docker', ['compose', '-p', PROJECT, '--env-file', secretsFile, '-f', path.join(repo, 'deploy/docker-compose.yml'), '-f', path.join(here, 'docker-compose.load.yml'), ...args], o);

/** SQL as the superuser of the proof stack's own Postgres container. */
export const sql = (text, db = 'xperienz') => run('docker', ['exec', '-i', name('postgres'), 'psql', '-X', '-q', '-At', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', db], { input: text }).stdout.trim();
export const quote = (s) => `'${String(s).replaceAll("'", "''")}'`;
export const garage = (args, o) => run('docker', ['exec', name('garage'), '/garage', ...args], o);

export async function dockerReady() {
	if (run('docker', ['info'], { ok: true }).status !== 0) throw new Error('Docker is not running. Start Docker Desktop first (this script never restarts it).');
}
export async function healthy(secs = 240, services = PRODUCT) {
	const end = Date.now() + secs * 1000;
	for (;;) {
		const o = run('docker', ['inspect', '--format', '{{.Name}} {{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}healthy{{end}}', ...services.map((s) => name(s))], { ok: true }).stdout;
		const bad = services.filter((s) => !o.includes(`/${name(s)} running healthy`));
		if (!bad.length) return;
		if (Date.now() > end) throw new Error(`Not ready: ${bad.join(', ')}. See: docker logs ${name(bad[0])}`);
		await sleep(2000);
	}
}

// ---- HTTPS client: one keep-alive connection pool per person, like a browser (Caddy's local CA is not trusted here).
export class Person {
	constructor(email, displayName) {
		this.email = email; this.name = displayName; this.cookie = '';
		this.agent = new https.Agent({ keepAlive: true, maxSockets: 6, rejectUnauthorized: false });
	}
	/** One request; resolves { status, headers, body (Buffer), ms (time to the last byte) }. */
	raw(method, url, body, { headers = {}, timeout = 60000 } = {}) {
		return new Promise((resolve, reject) => {
			const t0 = performance.now();
			const data = body === undefined ? undefined : Buffer.from(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body));
			const req = https.request({ host: '127.0.0.1', port: 8099, servername: 'localhost', method, path: url, agent: this.agent, timeout, headers: { host: HOST, origin: ORIGIN, accept: '*/*', 'accept-encoding': 'gzip', ...(this.cookie ? { cookie: this.cookie } : {}), ...(data && typeof body !== 'string' && !Buffer.isBuffer(body) ? { 'content-type': 'application/json' } : {}), ...(data ? { 'content-length': data.length } : {}), ...headers } }, (res) => {
				const chunks = [];
				res.on('data', (c) => chunks.push(c));
				res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body: Buffer.concat(chunks), ms: performance.now() - t0 }));
				res.on('error', reject);
			});
			req.on('timeout', () => req.destroy(new Error('timeout')));
			req.on('error', reject);
			if (data) req.write(data);
			req.end();
		});
	}
	/** JSON helper that throws on an error status (unless ok:false). */
	async call(method, url, body, { ok = true, headers } = {}) {
		for (let tries = 0; ; tries++) {
			let r;
			try { r = await this.raw(method, url, body, { headers }); } catch (e) { if (tries < 3) { await sleep(1000); continue; } throw e; }
			let text = r.body.toString('utf8');
			if (r.headers['content-encoding'] === 'gzip') text = (await import('node:zlib')).gunzipSync(r.body).toString('utf8');
			if (r.status >= 400 && ok) {
				if (r.status >= 502 && tries < 5) { await sleep(1000); continue; }
				throw new Error(`${this.name}: ${method} ${url} -> ${r.status} ${text.slice(0, 300)}`);
			}
			const data = text && (r.headers['content-type'] ?? '').includes('json') ? JSON.parse(text) : {};
			return Object.assign(data && typeof data === 'object' ? data : {}, { _status: r.status });
		}
	}
	get(u, o) { return this.call('GET', u, undefined, o); }
	post(u, b, o) { return this.call('POST', u, b ?? {}, o); }
	put(u, b, o) { return this.call('PUT', u, b ?? {}, o); }
	patch(u, b, o) { return this.call('PATCH', u, b, o); }
	/**
	 * Signs in without Google or an emailed code (neither exists in this stack): accepts the person's
	 * pending invitations the way a sign-in does (app.auth_accept_invitation) and opens a session
	 * (app.auth_create_session) with a token the harness knows. Everything after this is the real API.
	 */
	async signIn() {
		const { createHash, randomBytes } = await import('node:crypto');
		const token = randomBytes(32), hash = createHash('sha256').update(token).digest('hex');
		const row = sql(`select id, studio_id from app.users where email = ${quote(this.email)}::citext`);
		if (!row) throw new Error(`no user ${this.email}`);
		const [id, studio] = row.split('|');
		sql(`select app.auth_accept_invitation(i.id, now()) from app.invitations i where i.user_id = '${id}' and i.accepted_at is null and i.revoked_at is null;
			select app.auth_create_session('${studio}', '${id}', decode('${hash}', 'hex'), now(), now() + interval '30 days', 'load', null, null)`);
		this.cookie = `__Host-xp_session=${token.toString('base64url')}`;
		this.id = id;
		return this;
	}
}

// ---- Uploads and processing (the real routes: signed part links straight to the object store)
/** Starts one upload and sends its parts; resolves the upload record once `complete` was answered. */
export async function upload(p, project, file, { version, slot_name, purpose = 'review', note, dir = demoMedia, contentName } = {}) {
	const full = path.isAbsolute(file) ? file : path.join(dir, file), size = fs.statSync(full).size;
	const t0 = performance.now();
	const u = await p.post(`/api/projects/${project}/uploads`, { filename: contentName ?? path.basename(full), size, purpose, ...(version ? { version_id: version } : {}), ...(slot_name ? { slot_name } : {}), ...(note ? { note } : {}) });
	const { parts } = await p.post(`/api/uploads/${u.upload_id}/parts`, { parts: Array.from({ length: u.parts }, (_, i) => i + 1) });
	const fh = await fs.promises.open(full, 'r');
	try {
		let next = 0;
		await Promise.all(Array.from({ length: Math.min(4, parts.length) }, async () => {
			for (let x; (x = parts[next++]); ) {
				const len = Math.min(u.part_bytes, size - (x.number - 1) * u.part_bytes), buf = Buffer.alloc(len);
				await fh.read(buf, 0, len, (x.number - 1) * u.part_bytes); // async: a synchronous read of a 100 MB part froze the generator for seconds
				const r = await fetch(x.url, { method: 'PUT', body: buf });
				if (!r.ok) throw new Error(`upload ${file} part ${x.number}: ${r.status} ${(await r.text()).slice(0, 200)}`);
				await r.arrayBuffer();
			}
		}));
	} finally { await fh.close(); }
	await p.post(`/api/uploads/${u.upload_id}/complete`, {});
	return { ...u, file, size, upload_ms: performance.now() - t0 };
}
/** Waits until every file is `ready` (rows of app.files); throws on a failed or rejected one. */
export async function ready(files, secs = 1800) {
	const ids = files.map((f) => quote(f.file_id)).join(',');
	const end = Date.now() + secs * 1000;
	for (;;) {
		const s = sql(`select string_agg(status || coalesce(' ' || failure_code, ''), ',') from app.files where id in (${ids})`).split(',');
		if (s.every((x) => x === 'ready')) return;
		if (s.some((x) => /failed|rejected/.test(x))) throw new Error('processing failed: ' + s);
		if (Date.now() > end) throw new Error('processing took too long: ' + s);
		await sleep(2000);
	}
}
export const stepDay = (iso, k) => {
	const d = new Date(iso + 'T00:00:00Z');
	while (k) { d.setUTCDate(d.getUTCDate() + Math.sign(k)); if (d.getUTCDay() % 6) k -= Math.sign(k); }
	return d.toISOString().slice(0, 10);
};
export const D = (k) => stepDay(new Date().toISOString().slice(0, 10), k);
