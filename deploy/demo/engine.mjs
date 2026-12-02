// Builds a world through the product's own HTTP API, in time order.
//
// The clock cannot be turned back, so the past is made the other way round: everything happens
// "now", and before the story moves on by a day the whole database is moved a working day into the
// past (demo.shift, shift.sql). Day 0 is today. Within a day, each step is put at its hour the
// same way.
import fs from 'node:fs';
import path from 'node:path';
import { ORIGIN, sql, quote, sleep, work, today, run } from './lib.mjs';

export const stepDay = (iso, k) => {
	const d = new Date(iso + 'T00:00:00Z');
	while (k) { d.setUTCDate(d.getUTCDate() + Math.sign(k)); if (d.getUTCDay() % 6) k -= Math.sign(k); }
	return d.toISOString().slice(0, 10);
};
export const readMessages = () => run('docker', ['exec', 'xperienz-demo-api', 'sh', '-c', 'cat /capture/messages.jsonl 2>/dev/null || true']).stdout.split('\n').filter(Boolean).map((l) => JSON.parse(l));

export class Person {
	constructor(email, name) { this.email = email; this.name = name; this.cookie = ''; }
	async call(method, url, body, { ok = true, headers = {} } = {}) {
		for (let tries = 0; ; tries++) {
			const r = await fetch(ORIGIN + url, { method, redirect: 'manual', headers: { origin: ORIGIN, cookie: this.cookie, ...(body === undefined ? {} : { 'content-type': 'application/json' }), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
			for (const c of r.headers.getSetCookie()) { const [pair] = c.split(';'), [k] = pair.split('='); this.cookie = [...this.cookie.split('; ').filter((x) => x && !x.startsWith(k + '=')), pair].join('; '); }
			const text = await r.text();
			const data = text && (r.headers.get('content-type') ?? '').includes('json') ? JSON.parse(text) : text;
			if (r.status >= 400 && ok) {
				if (r.status >= 502 && tries < 5) { await sleep(1000); continue; }
				throw new Error(`${this.name}: ${method} ${url} -> ${r.status} ${text.slice(0, 400)}\n${JSON.stringify(body)?.slice(0, 500)}`);
			}
			return Object.assign(data && typeof data === 'object' ? data : {}, { _status: r.status, _location: r.headers.get('location') });
		}
	}
	get(u, o) { return this.call('GET', u, undefined, o); }
	post(u, b, o) { return this.call('POST', u, b, o); }
	put(u, b, o) { return this.call('PUT', u, b, o); }
	patch(u, b, o) { return this.call('PATCH', u, b, o); }
	del(u, o) { return this.call('DELETE', u, undefined, o); }
	/** The real Google callback, with the demo's stand-in for Google (deploy/demo/app). */
	async google() {
		const s = await this.get('/api/auth/google/start', { headers: { 'x-demo-seed': '1' } });
		const u = new URL(s._location), q = new URLSearchParams({ code: `${u.searchParams.get('nonce')}.${this.email}`, state: u.searchParams.get('state') });
		const r = await this.get(`/api/auth/google/callback?${q}`);
		if (/not_invited|error/.test(r._location ?? 'error')) throw new Error(`${this.name} could not sign in: ${r._location}`);
		return this.who();
	}
	/** The real sign-in code, read from the captured email. */
	async code() {
		const c = await this.post('/api/auth/code/request', { identifier: this.email });
		for (let i = 0; i < 40; i++) {
			const m = readMessages().filter((x) => x.to === this.email && /\b\d{6}\b/.test(x.subject + x.text) && /code/i.test(x.subject + x.text)).pop();
			const code = m && Date.parse(m.at) > Date.now() - 20000 && /\b(\d{6})\b/.exec(`${m.subject} ${m.text}`)?.[1];
			if (code) { const v = await this.post('/api/auth/code/verify', { challenge_id: c.challenge_id, code }, { ok: false }); if (v._status < 400) return this.who(); }
			await sleep(250);
		}
		throw new Error(`no sign-in code for ${this.email}`);
	}
	async who() { this.id = (await this.get('/api/me')).user_id; return this; }
	async back() { await this.post('/api/test/sign-in-as', { email: this.email }); return this; }
}

/** Everything the notifier was asked to do is done. Its 30-second wait for an Undo and its quiet
 *  hours at night are skipped: in the story it is daytime. */
export async function settle(secs = 60) {
	const m = (Math.floor(Date.now() / 60000) + 330) % 1440; // minutes of the day in India
	const zone = m >= 540 && m < 1260 ? 'Asia/Kolkata' : m >= 1260 || m < 31 ? 'UTC' : 'Pacific/Kiritimati';
	sql(`insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) select id, studio_id, '${zone}', 'browser' from app.users on conflict (user_id) do update set time_zone = excluded.time_zone, time_zone_source = excluded.time_zone_source;
		update app.notify_sends set send_after = now() where status in ('held', 'queued') and send_after > now()`);
	for (let i = 0; i < secs * 4; i++) {
		if (sql("update app.notify_outbox set at = at - interval '31 seconds' where status = 'pending' and at > now() - interval '31 seconds'; update app.notify_sends set send_after = now() where status in ('held', 'queued') and send_after > now(); select (select count(*) from app.notify_outbox where status <> 'done') + (select count(*) from app.notify_sends where status in ('queued', 'held', 'sending'))") === '0') return;
		await sleep(250);
	}
	console.log('  (the notifier still has something to do: ' + sql("select string_agg(event || ' ' || status, ', ') from app.notify_sends where status in ('queued', 'held', 'sending')") + ')');
}
export const ownTimeZones = () => sql('update app.notify_profiles set time_zone = null, time_zone_source = null');

export class Clock {
	constructor() { this.day = null; this.windows = []; this.now = today(); }
	/** The calendar day that will be `k` working days from today when the world is finished. */
	D(k) { return stepDay(this.now, k - this.day); }
	async run(steps) {
		steps.sort((a, b) => a.d - b.d || (a.d === 0 ? b.at - a.at : a.at < b.at ? -1 : a.at > b.at ? 1 : 0));
		this.day = steps[0].d;
		for (const s of steps) {
			if (s.d !== this.day) await this.close(s.d);
			const t0 = new Date();
			await s.fn(this);
			if (this.windows.length) this.windows.at(-1).t1 = t0;
			this.windows.push({ t0, at: s.at });
			await sleep(60);
		}
		await this.close(null);
	}
	/** The captured messages live in the database meanwhile, so that they move in time with it. */
	keepMessages() {
		const all = readMessages(), fresh = all.slice(this.kept ?? 0);
		if (fresh.length) sql(fresh.map((m, i) => `insert into demo.messages values (${(this.kept ?? 0) + i}, ${quote(JSON.stringify(m))});`).join(''));
		this.kept = all.length;
	}
	async close(next) {
		await settle();
		this.keepMessages();
		this.windows.at(-1).t1 = new Date(Date.now() + 50);
		console.log(`  day ${this.day} done`);
		const end = new Date();
		const ms = (w) => { if (this.day === 0) return end - w.at * 60000 - w.t0; const ist = new Date(w.t0.getTime() + 330 * 60000); return Date.parse(`${ist.toISOString().slice(0, 10)}T${w.at}:00Z`) - ist.getTime(); };
		const w = this.windows.map((x) => ({ ...x, ms: ms(x) }));
		const order = [...w.filter((x) => x.ms <= 0), ...w.filter((x) => x.ms > 0).reverse()];
		const g = this.now;
		let q = 'begin;' + order.map((x) => `select demo.shift('${g}','${g}',${quote(x.t0.toISOString())},${quote(x.t1.toISOString())},'${x.ms} milliseconds');`).join('');
		if (next !== null) { q += `select demo.shift('${g}','${stepDay(g, this.day - next)}');`; this.day = next; }
		sql(q + 'commit;');
		this.firstToday = this.day === 0 && next === null ? new Date(Math.min(...w.map((x) => x.t0.getTime() + x.ms))) : this.firstToday;
		this.windows = [];
	}
}

const MEDIA = path.join(work, 'media');
/** One file through the real upload (parts, signed links) into a version's slot, or the brief. */
export async function upload(p, project, file, { version, slot, slot_name, purpose = 'review', note } = {}) {
	const data = fs.readFileSync(path.join(MEDIA, file));
	const u = await p.post(`/api/projects/${project}/uploads`, { filename: file, size: data.length, purpose, ...(version ? { version_id: version } : {}), ...(slot ? { slot_id: slot } : slot_name ? { slot_name } : {}), ...(note ? { note } : {}) });
	const { parts } = await p.post(`/api/uploads/${u.upload_id}/parts`, { parts: Array.from({ length: u.parts }, (_, i) => i + 1) });
	await Promise.all(parts.map(async (x) => { const r = await fetch(x.url, { method: 'PUT', body: data.subarray((x.number - 1) * u.part_bytes, x.number * u.part_bytes) }); if (!r.ok) throw new Error(`upload ${file}: ${r.status} ${await r.text()}`); }));
	await p.post(`/api/uploads/${u.upload_id}/complete`, {});
	return u;
}
export async function ready(files, secs = 240) {
	const ids = files.map((f) => quote(f.file_id)).join(',');
	for (let i = 0; i < secs * 2; i++) {
		const s = sql(`select string_agg(status || coalesce(' ' || failure_code, ''), ',') from app.files where id in (${ids})`).split(',');
		if (s.every((x) => x === 'ready')) return;
		if (s.some((x) => /failed|rejected/.test(x))) throw new Error('processing failed: ' + s);
		await sleep(500);
	}
	throw new Error('processing took too long');
}
