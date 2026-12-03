// Seeds the proof stack through its HTTP API: one studio (made by `bootstrap`), five staff, five
// projects with three client people each (20 people), a plan each, and versions with media in the
// real pipeline. Writes out/world.json for the load script.   node deploy/load/seed.mjs
import fs from 'node:fs';
import path from 'node:path';
import { Person, upload, ready, sql, quote, name, sleep, say, out, D } from './lib.mjs';

fs.mkdirSync(out, { recursive: true });
const world = { people: [], projects: [] };
const staff = Object.fromEntries([['asha', 'Asha Shah'], ['lena', 'Lena Fischer'], ['arjun', 'Arjun Mehta'], ['meera', 'Meera Nair'], ['nina', 'Nina Roy']].map(([k, n]) => [k, new Person(`${k}@xperienz.example`, n)]));
const { asha, lena, arjun, meera, nina } = staff;

await asha.signIn();
const roles = Object.fromEntries((await asha.get('/api/admin/roles')).filter((r) => r.is_builtin).map((r) => [r.builtin_key, r.id]));
for (const [who, role] of [[lena, 'lead'], [arjun, 'artist'], [meera, 'artist'], [nina, 'artist']]) {
	await asha.post('/api/admin/invitations/studio', { display_name: who.name, email: who.email, role_id: roles[role], is_freelancer: false });
	await who.signIn();
}
say('Studio people are in.');

const brands = [['Kestrel', 'kestrel'], ['Orrin', 'orrin'], ['Tove', 'tove'], ['Halden', 'halden'], ['Juniper', 'juniper']];
const clients = [];
const projects = [];
for (const [i, [brand, dom]] of brands.entries()) {
	const lead = new Person(`lead@${dom}.example`, `${brand} Lead`), r1 = new Person(`rev1@${dom}.example`, `${brand} Reviewer One`), r2 = new Person(`rev2@${dom}.example`, `${brand} Reviewer Two`);
	const p = await lena.post('/api/projects', { name: `${brand} campaign`, company_name: brand, round_limit: 3, client_person: { name: lead.name, contact: lead.email, send_now: true } });
	await lena.put(`/api/projects/${p.id}/contact`, { user_id: lena.id });
	for (const r of [r1, r2]) await lena.post(`/api/projects/${p.id}/invitations`, { display_name: r.name, email: r.email, role_id: roles.client_reviewer });
	const artist = [arjun, meera, nina][i % 3];
	const plan = await lena.put(`/api/projects/${p.id}/plan/table`, { accept_access_ends: true, rows: [
		{ name: 'Look still', kind: 'review', planned_start: D(1), planned_end: D(4), user_ids: [artist.id] },
		{ name: 'Hero film', kind: 'review', planned_start: D(5), planned_end: D(12), user_ids: [artist.id] },
		{ name: 'Final delivery', kind: 'delivery', planned_start: D(13), planned_end: D(16), user_ids: [artist.id] }], remove: [] });
	await lena.post(`/api/projects/${p.id}/plan/send`, {});
	for (const c of [lead, r1, r2]) await c.signIn();
	const d = await lead.get(`/api/projects/${p.id}/plan`);
	await lead.post(`/api/projects/${p.id}/plan/confirm`, { version: d.sent_version ?? d.version ?? d.snapshot?.version ?? 1 });
	clients.push(lead, r1, r2);
	projects.push({ id: p.id, name: `${brand} campaign`, brand, artist, m: { look: plan.ids[0], hero: plan.ids[1], final: plan.ids[2] }, people: [lead, r1, r2], versions: [] });
	say(`Project ${brand} ready.`);
}

// Versions with media (demo sample files, read only). Each: [project index, milestone, files by slot]
const jobs = [
	[0, 'look', { Look: 'fig-front-v1.png' }], [0, 'hero', { 'Hero film': 'juniper-film-v1.mp4', Bottle: 'juniper-bottle-v1.glb' }],
	[1, 'hero', { Film: 'orrin-film-v1.mp4' }], [2, 'look', { Jar: 'tove-jar-v1.png', Top: 'fig-top-v1.png' }],
	[3, 'hero', { Film: 'spring-film-v1.mp4', Model: 'tove-jar-model.glb' }], [4, 'look', { Hero: 'juniper-hero-v1.png' }]
];
const pending = [];
for (const [pi, m, files] of jobs) {
	const pr = projects[pi], by = pr.artist;
	const v = await by.post(`/api/projects/${pr.id}/versions`, { milestone_id: pr.m[m], kind: 'review' });
	const ups = [];
	for (const [slot_name, f] of Object.entries(files)) ups.push(await upload(by, pr.id, f, { version: v.id, slot_name, purpose: 'review' }));
	pending.push({ pr, by, v, ups });
}
say('Uploads sent; waiting for processing.');
await ready(pending.flatMap((x) => x.ups));
for (const { pr, v } of pending) {
	await lena.post(`/api/projects/${pr.id}/versions/${v.id}/share`, {});
}
// A share waits (SHARE_HOLD_SECONDS, 5 minutes) before the client has it.
say('Shares pressed; waiting until the clients have every version.');
const ids = pending.map((x) => quote(x.v.id)).join(',');
for (const end = Date.now() + 20 * 60_000; ;) {
	const [shared, waiting] = sql(`select (select count(*) from app.versions where id in (${ids}) and visibility = 'shared'), (select count(*) from app.pending_shares where version_id in (${ids}))`).split('|').map(Number);
	if (shared === pending.length) break;
	if (shared + waiting < pending.length) throw new Error(`A share was refused: ${shared} shared and ${waiting} waiting, of ${pending.length}. See docker logs ${name('api')}`);
	if (Date.now() > end) throw new Error(`Still ${waiting} shares waiting`);
	await sleep(5000);
}
for (const { pr, v } of pending) {
	const d = await lena.get(`/api/projects/${pr.id}/versions/${v.id}`);
	pr.versions.push({ id: v.id, items: d.items.map((i) => ({ id: i.id, slot: i.slot_name, file_id: i.file?.id, kind: i.file?.media_kind })) });
}
for (const pr of projects) world.projects.push({ id: pr.id, name: pr.name, brand: pr.brand, versions: pr.versions, people: pr.people.map((x) => x.email) });
world.people = [...Object.values(staff), ...clients].map((x) => ({ email: x.email, name: x.name, staff: x.email.endsWith('xperienz.example') }));
fs.writeFileSync(path.join(out, 'world.json'), JSON.stringify(world, null, 1));
say(`Seeded: ${world.projects.length} projects, ${world.people.length} people. Written to out/world.json`);
