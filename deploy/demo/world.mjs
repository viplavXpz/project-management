// The sample world: people, brands and eight projects, each told as a story in working days
// relative to today (0). Fictional brands only. The comments of Version 1 ask for exactly what the
// Version 2 files change (media/scenes.js).
import { Person, upload, ready } from './engine.mjs';
import { compose, sql } from './lib.mjs';

const P = {
	asha: new Person('asha@xperienz.example', 'Asha Shah'), lena: new Person('lena@xperienz.example', 'Lena Fischer'),
	arjun: new Person('arjun@xperienz.example', 'Arjun Mehta'), meera: new Person('meera@xperienz.example', 'Meera Nair'),
	kavya: new Person('kavya.rao@mail.example', 'Kavya Rao'),
	riya: new Person('riya@kestrel.example', 'Riya Kapoor'), dev: new Person('dev@kestrel.example', 'Dev Malik'),
	sam: new Person('sam@orrin.example', 'Sam Ortega'), theo: new Person('theo@orrin.example', 'Theo Lindt'),
	nils: new Person('nils@tove.example', 'Nils Berg'), ines: new Person('ines@halden.example', 'Ines Weber')
};
const { asha, lena, arjun, meera, kavya, riya, dev, sam, theo, nils, ines } = P;
const steps = [];
const on = (d, at, fn) => steps.push({ d, at, fn });
const pr = {}; // what the stories made, by name

// ---- Small verbs
async function project(key, name, company, { limit = 3, client } = {}) {
	const r = await lena.post('/api/projects', { name, company_name: company, round_limit: limit, ...(client ? { client_person: client } : {}) });
	pr[key] = { id: r.id, name, m: {}, v: {} };
	await lena.put(`/api/projects/${r.id}/contact`, { user_id: lena.id });
	return pr[key];
}
/** rows: [key, name, kind, from, to, people] in days from today */
async function plan(c, p, rows) {
	const old = (await lena.get(`/api/projects/${p.id}/milestones`));
	const existing = (Array.isArray(old) ? old : old.milestones ?? old.items ?? []).map((m) => m.id);
	const known = Object.values(p.m);
	const r = await lena.put(`/api/projects/${p.id}/plan/table`, {
		accept_access_ends: true,
		rows: rows.map(([k, name, kind, a, b, who]) => ({ ...(p.m[k] ? { id: p.m[k] } : { name, kind }), ...(a === undefined ? {} : { planned_start: c.D(a), planned_end: c.D(b) }), ...(who ? { user_ids: who.map((x) => x.id) } : {}) })),
		remove: existing.filter((id) => !known.includes(id))
	});
	rows.forEach(([k], i) => (p.m[k] = r.ids[i]));
}
const send = (p) => lena.post(`/api/projects/${p.id}/plan/send`, {});
async function confirm(who, p) {
	let d = await who.get(`/api/projects/${p.id}/plan`, { ok: false });
	// Someone who has signed in before joins a further project with their next sign-in.
	if (d._status === 404) { await who.code(); d = await who.get(`/api/projects/${p.id}/plan`); }
	await who.post(`/api/projects/${p.id}/plan/confirm`, { version: d.sent_version ?? d.version ?? d.snapshot?.version ?? 1 });
}
async function invite(who, p, role) { await lena.post(`/api/projects/${p.id}/invitations`, { display_name: who.name, email: who.email, role_id: pr.roles[role] }); }
const done = (p, k, by = lena, status = 'done') => by.put(`/api/projects/${p.id}/milestones/${p.m[k]}/status`, { status });
/** files: {slot name: file}. Makes a version, uploads through the real pipeline, waits until it is ready. */
async function version(by, p, k, v, files, { kind = 'review', note } = {}) {
	const m = p.m[k], r = await by.post(`/api/projects/${p.id}/versions`, { milestone_id: m, kind });
	p.v[v] = r.id;
	const slots = await lena.get(`/api/projects/${p.id}/milestones/${m}/slots`);
	const list = Array.isArray(slots) ? slots : slots.slots ?? slots.items ?? [];
	const ups = [];
	for (const [slot_name, f] of Object.entries(files)) ups.push(await upload(by, p.id, f, { version: r.id, slot: list.find((s) => s.name === slot_name)?.id, slot_name, purpose: kind === 'final' ? 'final' : 'review' }));
	if (note) await by.patch(`/api/projects/${p.id}/versions/${r.id}`, { note });
	await ready(ups);
}
async function items(by, p, v) { return (await by.get(`/api/projects/${p.id}/versions/${p.v[v]}`)).items; }
const share = (p, v, by = lena) => by.post(`/api/projects/${p.id}/versions/${p.v[v]}/share`, {});
/** list: [slot name, text, [x, y, w, h] or null, frame]; gives the comment ids */
async function comments(by, p, v, list) {
	const its = await items(by, p, v), ids = [];
	for (const [slot, body, r, frame] of list) {
		const it = its.find((i) => i.slot_name === slot);
		const f = frame === undefined ? {} : { frame };
		ids.push((await by.post(`/api/projects/${p.id}/versions/${p.v[v]}/comments`, { item_id: it.id, body, anchor: r ? (r.length === 2 ? { kind: 'point', x: r[0], y: r[1], ...f } : { kind: 'rect', x: r[0], y: r[1], w: r[2], h: r[3], ...f }) : { kind: 'whole', ...f } })).id);
	}
	return ids;
}
const feedback = (by, p, v, drafts, more = {}) => by.post(`/api/projects/${p.id}/versions/${p.v[v]}/send-feedback`, { drafts, chosen: drafts, verdicts: [], approve_items: [], ...more });
const give = (p, ids, to) => lena.post(`/api/projects/${p.id}/comments/assign`, { comment_ids: ids, user_id: to.id });
const made = async (by, p, ids) => { for (const id of ids) await by.put(`/api/projects/${p.id}/comments/${id}/done`, { done: true }); };
const address = async (p, v, ids) => { for (const id of ids) await lena.put(`/api/projects/${p.id}/versions/${p.v[v]}/addresses/${id}`, {}); };
const approve = (by, p, v) => by.post(`/api/projects/${p.id}/versions/${p.v[v]}/approve`, {});
const verify = async (by, p, ids) => { for (const id of ids) await by.put(`/api/projects/${p.id}/comments/${id}/verdict`, { verified: true }); };
/** They gave a number and saw the notice about WhatsApp, as at a first sign-in. */
const phone = (who, number) => asha.post('/api/test/notify/informed', { email: who.email, phone: number });
const note = (p, body, client) => lena.put(`/api/projects/${p.id}/note`, { body, send_to_client: !!client });

// ---- The studio
on(-46, '10:00', async (c) => {
	compose(['run', '--rm', '--no-deps', '-T', 'api', 'xp-demo', 'bootstrap', asha.email, asha.name]);
	await asha.google();
	const roles = await asha.get('/api/admin/roles');
	pr.roles = Object.fromEntries(roles.filter((r) => r.is_builtin).map((r) => [r.builtin_key, r.id]));
	for (const [who, role] of [[lena, 'lead'], [arjun, 'artist'], [meera, 'artist'], [kavya, 'freelancer']])
		await asha.post('/api/admin/invitations/studio', { display_name: who.name, email: who.email, role_id: pr.roles[role] ?? pr.roles.artist, is_freelancer: who === kavya, ...(who === kavya ? { access_ends_on: c.D(8) } : {}) });
	for (const who of [lena, arjun, meera]) await who.google();
	await kavya.code();
	await phone(meera, '+447700900103');
	for (const [name, items] of [['Film', [['Look stills', 'review', 5], ['Modelling', 'internal', 5], ['Film', 'review', 8], ['Final delivery', 'delivery', 3]]], ['Stills', [['Stills', 'review', 6], ['Final delivery', 'delivery', 3]]]])
		await lena.post('/api/templates', { name, items: items.map(([name, kind, length_days]) => ({ name, kind, length_days })) });
});
on(-1, '09:30', async (c) => {
	await asha.put('/api/admin/calendar', { day_start: '10:00', day_end: '19:00', weekdays: [1, 2, 3, 4, 5], holidays: [{ date: c.D(7), name: 'Studio away day' }, { date: c.D(19), name: 'Founders’ day' }] });
});

// ---- 8. Spring pilot (Tove): finished, archived, with a rich history
on(-45, '11:00', async (c) => {
	const p = await project('spring', 'Spring pilot', 'Tove', { client: { name: nils.name, contact: nils.email, send_now: true } });
	await plan(c, p, [['still', 'Jar still', 'review', -44, -40, [meera]], ['film', 'Turntable film', 'review', -39, -31, [arjun]], ['final', 'Final delivery', 'delivery', -30, -27, [meera]]]);
	await send(p);
	await nils.code(); await confirm(nils, p);
});
on(-42, '15:20', async () => { const p = pr.spring; await version(meera, p, 'still', 'v1', { Jar: 'spring-jar-v1.png' }); await share(p, 'v1'); });
on(-41, '10:40', async () => {
	const p = pr.spring;
	p.c = await comments(nils, p, 'v1', [['Jar', 'The label is too small to read on a phone. Could it be about a quarter bigger?', [.40, .42, .18, .24]], ['Jar', 'The light is a little cold for spring. Warmer, please.', null], ['Jar', 'Could we have a cup of tea next to it?', [.70, .74]]]);
	await feedback(nils, p, 'v1', p.c);
});
on(-41, '11:30', async () => { await give(pr.spring, pr.spring.c, meera); });
on(-40, '16:00', async () => { const p = pr.spring; await made(meera, p, p.c); await version(meera, p, 'still', 'v2', { Jar: 'spring-jar-v2.png' }); await address(p, 'v2', p.c); await share(p, 'v2'); });
on(-39, '12:10', async () => { const p = pr.spring; await verify(nils, p, p.c); await approve(nils, p, 'v2'); });
on(-35, '14:00', async (c) => { const p = pr.spring; const r = await lena.post(`/api/projects/${p.id}/date-changes`, { milestone_id: p.m.final, kind: 'move', to_date: c.D(-25), reason: 'The film needs two more days of rendering for the 4K master.' }); p.dc = r.id; });
on(-34, '09:50', async () => { await nils.post(`/api/date-changes/${pr.spring.dc}/decide`, { approve: true }); });
on(-33, '17:10', async () => { const p = pr.spring; await version(arjun, p, 'film', 'f1', { Film: 'spring-film-v1.mp4' }); await share(p, 'f1'); });
on(-31, '11:00', async () => { await approve(nils, pr.spring, 'f1'); });
on(-27, '15:00', async () => { const p = pr.spring; await version(meera, p, 'final', 'final', { 'Jar still': 'spring-jar-v2.png', 'Turntable film': 'spring-film-v1.mp4' }, { kind: 'final' }); await lena.post(`/api/projects/${p.id}/versions/${p.v.final}/release`, {}); await done(p, 'final'); });
on(-18, '10:05', async () => { await lena.post(`/api/projects/${pr.spring.id}/archive`, {}); });

// ---- 6. Cedar soap film (Kestrel): delivered, final files downloadable
on(-38, '10:30', async (c) => {
	const p = await project('cedar', 'Cedar soap film', 'Kestrel', { client: { name: riya.name, contact: riya.email, send_now: true } });
	await plan(c, p, [['film', 'Film', 'review', -30, -10, [arjun]], ['final', 'Final delivery', 'delivery', -9, -3, [arjun]]]);
	await send(p);
	await riya.code(); await phone(riya, '+447700900101'); await confirm(riya, p);
});
on(-12, '16:30', async () => { const p = pr.cedar; await version(arjun, p, 'film', 'v1', { Film: 'cedar-film-final.mp4' }); await share(p, 'v1'); });
on(-11, '12:00', async () => { await approve(riya, pr.cedar, 'v1'); });
on(-4, '15:40', async () => { const p = pr.cedar; await version(arjun, p, 'final', 'final', { 'Film master': 'cedar-film-final.mp4', 'Key still': 'cedar-soap-final.png' }, { kind: 'final' }); await lena.post(`/api/projects/${p.id}/versions/${p.v.final}/release`, {}); await done(p, 'final'); });

// ---- 1. Juniper launch (Kestrel): the main client demo
on(-16, '11:00', async (c) => {
	const p = await project('juniper', 'Juniper launch', 'Kestrel');
	await invite(riya, p, 'client_lead'); await invite(dev, p, 'client_reviewer');
	await dev.code();
	await plan(c, p, [['look', 'Look still', 'review', -15, -8, [arjun]], ['model', 'Modelling', 'internal', -12, -5, [arjun]], ['hero', 'Hero film', 'review', -7, 3, [arjun]], ['final', 'Final delivery', 'delivery', 4, 12, [arjun]]]);
	await send(p);
	await upload(lena, p.id, 'juniper-brief.pdf', { purpose: 'brief', note: 'The signed-off creative brief' });
	await upload(lena, p.id, 'juniper-angle-v1.png', { purpose: 'brief', note: 'Reference: the angle Kestrel likes' });
});
on(-15, '10:15', async () => { await confirm(riya, pr.juniper); });
on(-10, '16:00', async () => { const p = pr.juniper; await version(arjun, p, 'look', 'l1', { Look: 'juniper-angle-v1.png' }); await share(p, 'l1'); });
on(-9, '12:20', async () => { await approve(riya, pr.juniper, 'l1'); });
on(-5, '17:45', async () => { await done(pr.juniper, 'model'); });
on(-1, '15:10', async () => { const p = pr.juniper; await version(arjun, p, 'hero', 'h1', { 'Hero still': 'juniper-hero-v1.png', 'Hero film': 'juniper-film-v1.mp4', Bottle: 'juniper-bottle-v1.glb' }, { note: 'First look at the hero set. Please check the cap and the print size.' }); await share(p, 'h1'); });
on(-1, '16:00', async (c) => {
	const p = pr.juniper;
	await lena.post(`/api/projects/${p.id}/date-changes`, { milestone_id: p.m.final, kind: 'move', to_date: c.D(14), reason: 'You asked for three social cut-downs. They need two more days.' });
	await plan(c, p, [['look'], ['model'], ['hero'], ['social', 'Social cut-downs', 'review', 4, 9], ['final']]);
	await send(p);
});
on(0, 52, async () => {
	await comments(dev, pr.juniper, 'h1', [['Hero still', 'The logo gets lost on the glass. Could it be bigger?', [.41, .555, .155, .125]], ['Hero film', 'The black cap feels heavy here. Can we try a lighter metal?', [.60, .06, .14, .28], 26]]);
});
on(0, 47, async () => { await dev.post(`/api/projects/${pr.juniper.id}/plan/question`, { text: 'Our social team needs the cut-downs a day earlier. Is that possible?' }); });

// ---- 3. Fig candle stills (Kestrel): second review, 7 changes made, 1 not; late, with a reason
on(-20, '11:30', async (c) => {
	const p = await project('fig', 'Fig candle stills', 'Kestrel');
	await invite(riya, p, 'client_lead'); await invite(dev, p, 'client_reviewer');
	await plan(c, p, [['stills', 'Candle stills', 'review', -18, -2, [kavya]], ['final', 'Final delivery', 'delivery', -1, 6, [kavya]]]);
	await send(p);
});
on(-19, '15:00', async () => { await confirm(riya, pr.fig); });
on(-9, '14:30', async () => { const p = pr.fig; await version(kavya, p, 'stills', 'v1', { Front: 'fig-front-v1.png', 'From above': 'fig-top-v1.png' }); await share(p, 'v1'); });
on(-7, '11:15', async () => {
	const p = pr.fig;
	p.c = await comments(riya, p, 'v1', [
		['Front', 'The label should be bigger. It is the first thing people look for.', [.43, .40, .13, .29]],
		['Front', 'Please light the candle, with a small calm flame.', [.5, .28]],
		['Front', 'Take the lid off and lean it on the glass.', [.36, .22, .29, .12]],
		['Front', 'The background is too grey. Warmer and darker, like late evening.', null],
		['Front', 'Add one or two figs on the left.', [.16, .58, .18, .24]],
		['From above', 'Fill the wax a little higher.', [.40, .42, .22, .2]],
		['From above', 'The wood of the lid is too pale. A darker oak, please.', [.38, .16, .26, .2]],
		['From above', 'Can we see two candles in this one?', [.74, .5]]]);
	await feedback(riya, p, 'v1', p.c);
});
on(-7, '12:00', async () => { await give(pr.fig, pr.fig.c, kavya); });
on(-5, '18:00', async () => { await made(kavya, pr.fig, pr.fig.c.slice(0, 4)); });
on(-2, '17:30', async () => {
	const p = pr.fig;
	await made(kavya, p, p.c.slice(4, 7));
	await lena.post(`/api/projects/${p.id}/comments/${p.c[7]}/status`, { action: 'not_changing', reason: 'A second candle would hide the figs. We suggest it as its own picture in the next set.' });
	await version(kavya, p, 'stills', 'v2', { Front: 'fig-front-v2.png', 'From above': 'fig-top-v2.png' });
	await address(p, 'v2', p.c.slice(0, 7));
});
on(-1, '11:00', async () => { const p = pr.fig; await note(p, 'The stills are one day late: lighting a real flame in the glass took another night of rendering. The delivery date stays as agreed.', true); await share(p, 'v2'); });

// ---- 4. Tove tea jar stills: an extra round is asked for; the client answered two days late
on(-23, '10:45', async (c) => {
	const p = await project('tove', 'Tove tea jar stills', 'Tove', { limit: 2 });
	await invite(nils, p, 'client_lead');
	await plan(c, p, [['stills', 'Jar stills', 'review', -20, -3, [meera]], ['final', 'Final delivery', 'delivery', -2, 8]]);
	await send(p);
	await upload(lena, p.id, 'tove-jar-model.glb', { purpose: 'brief', note: 'The jar from the packaging team' });
});
on(-22, '13:00', async () => { await confirm(nils, pr.tove); });
on(-15, '16:20', async () => { const p = pr.tove; await version(meera, p, 'stills', 'v1', { Jar: 'tove-jar-v1.png' }); await share(p, 'v1'); });
on(-13, '10:30', async () => {
	const p = pr.tove;
	p.c = await comments(nils, p, 'v1', [['Jar', 'The label is hard to read. Bigger, please.', [.45, .40, .16, .26]], ['Jar', 'The lid should be the darker walnut.', [.40, .13, .19, .2]]]);
	await feedback(nils, p, 'v1', p.c);
});
on(-13, '11:10', async () => { await give(pr.tove, pr.tove.c, meera); });
on(-10, '15:50', async () => { const p = pr.tove; await made(meera, p, p.c); await version(meera, p, 'stills', 'v2', { Jar: 'tove-jar-v2.png' }); await address(p, 'v2', p.c); await share(p, 'v2'); });
on(-8, '14:00', async () => {
	const p = pr.tove; await verify(nils, p, p.c); const v = p.c;
	p.c2 = await comments(nils, p, 'v2', [['Jar', 'Better. The green could be deeper, like the tin.', null], ['Jar', 'Let us add a cup of tea on the right.', [.76, .7]]]);
	await feedback(nils, p, 'v2', p.c2, { verdicts: v });
});
on(-8, '14:40', async () => { await give(pr.tove, pr.tove.c2, meera); });
on(-5, '17:00', async () => { const p = pr.tove; await made(meera, p, p.c2); await version(meera, p, 'stills', 'v3', { Jar: 'tove-jar-v3.png' }); await address(p, 'v3', p.c2); await share(p, 'v3'); });
on(-1, '17:20', async () => {
	const p = pr.tove; await verify(nils, p, p.c2);
	p.c3 = await comments(nils, p, 'v3', [['Jar', 'One last thing: could the cup be the same green as the jar?', [.68, .62, .17, .2]], ['Jar', 'And a little steam over the tea, if it is quick.', [.76, .55]]]);
	await feedback(nils, p, 'v3', p.c3, { verdicts: p.c2 });
});

// ---- 7. Winter travel set (Orrin): Draft 2 ready to share, every fix marked Done by Meera
on(-17, '12:00', async (c) => {
	const p = await project('travel', 'Winter travel set', 'Orrin', { client: { name: sam.name, contact: sam.email, send_now: true } });
	await plan(c, p, [['layout', 'Layout', 'review', -15, -9, [meera]], ['stills', 'Set stills', 'review', -8, 2, [meera]], ['final', 'Final delivery', 'delivery', 3, 10]]);
	await send(p);
	await sam.code(); await phone(sam, '+447700900102'); await confirm(sam, p);
});
on(-11, '15:30', async () => { const p = pr.travel; await version(meera, p, 'layout', 'l1', { Layout: 'travel-layout-v1.png' }); await share(p, 'l1'); });
on(-9, '17:00', async (c) => { await lena.post(`/api/projects/${pr.travel.id}/versions/${pr.travel.v.l1}/record-approval`, { agreed: { via: 'call', agreed_on: c.D(-9), note: 'Sam approved the layout on our call and asked us to go on.' } }); });
on(-6, '13:30', async () => { const p = pr.travel; await version(meera, p, 'stills', 's1', { Set: 'travel-set-v1.png', 'Close-up': 'travel-close-v1.png' }); await share(p, 's1'); });
on(-4, '10:20', async () => {
	const p = pr.travel;
	p.c = await comments(sam, p, 's1', [['Set', 'The brown looks like autumn. Our winter colour is the dark green.', null], ['Set', 'The bands on the roll look thin. A bit wider.', [.225, .32, .075, .3]], ['Set', 'Make the bands tan, so they stand out.', [.42, .32, .075, .3]], ['Close-up', 'The strap must match the roll, so green here too.', [.64, .1, .2, .5]], ['Close-up', 'Less blue in the background.', [.12, .16]]]);
	await feedback(sam, p, 's1', p.c);
});
on(-4, '11:00', async () => { await give(pr.travel, pr.travel.c, meera); });
on(-1, '13:20', async () => { const p = pr.travel; await version(meera, p, 'stills', 's2', { Set: 'travel-set-v2.png', 'Close-up': 'travel-close-v2.png' }); await made(meera, p, p.c); });

// ---- 2. Orrin One film: eight comments just arrived, nobody has them yet
on(-18, '14:10', async (c) => {
	const p = await project('orrin', 'Orrin One film', 'Orrin');
	await invite(sam, p, 'client_lead'); await invite(theo, p, 'client_reviewer');
	await plan(c, p, [['dial', 'Dial still', 'review', -15, -7, [meera]], ['film', 'Film', 'review', -6, 1, [meera, arjun]], ['grade', 'Grade and sound', 'internal', 2, 5, [meera]], ['final', 'Final delivery', 'delivery', 6, 11]]);
	await send(p);
});
on(-17, '16:00', async () => { await confirm(sam, pr.orrin); await theo.code(); });
on(-8, '15:00', async () => { const p = pr.orrin; await version(meera, p, 'dial', 'd1', { Dial: 'orrin-dial-v1.png' }); await share(p, 'd1'); });
on(-7, '10:00', async () => { await approve(sam, pr.orrin, 'd1'); });
on(-2, '16:40', async () => { const p = pr.orrin; await version(arjun, p, 'film', 'f1', { Film: 'orrin-film-v1.mp4' }); await share(p, 'f1'); });
on(0, 34, async () => {
	const p = pr.orrin;
	p.c = await comments(sam, p, 'f1', [
		['Film', 'Our logo is too small. It has to read in the first second.', [.50, .34, .16, .10], 18],
		['Film', 'Set the hands to ten past ten, as in all our pictures.', [.42, .42, .3, .3], 30],
		['Film', 'The bezel is too shiny. Brushed steel, please.', [.40, .06, .42, .22], 44],
		['Film', 'This cut feels quick. Is there room to hold a little longer?', null, 59],
		['Film', 'The dial should be our dark blue.', [.36, .32, .24, .4], 84],
		['Film', 'Black strap for this launch, not brown.', [.36, .04, .12, .14], 96],
		['Film', 'The background is too bright. Darker, more like evening.', [.08, .2], 150],
		['Film', 'Warmer light on the last shot. Gold on the hands would help.', [.44, .42, .12, .16], 180]]);
});
on(0, 31, async () => { await theo.put(`/api/projects/${pr.orrin.id}/comments/${pr.orrin.c[5]}/disagree`, { disagree: true }); });
on(0, 26, async () => { await feedback(sam, pr.orrin, 'f1', pr.orrin.c); });

// ---- 5. Halden soundbar film: the plan is a draft, Ines is invited but has not heard from us
on(-2, '12:40', async (c) => {
	const p = await project('halden', 'Halden soundbar film', 'Halden', { client: { name: ines.name, contact: ines.email } });
	await plan(c, p, [['look', 'Look still', 'review', 1, 5], ['model', 'Modelling', 'internal', 3, 9, [meera]], ['film', 'Film', 'review', 13, 17, [meera, arjun]], ['final', 'Final delivery', 'delivery', 18, 21, [arjun]]]);
	await upload(lena, p.id, 'halden-brief.pdf', { purpose: 'brief', note: 'Brief from the first call' });
	await upload(lena, p.id, 'halden-reference.png', { purpose: 'brief', note: 'Reference: our proposal for the set' });
});

// ---- Last touches
on(0, 20, async () => {
	// An Admin looking around leaves an audit entry or two.
	const role = await asha.post('/api/admin/roles', { name: 'Producer', side: 'studio', project_scope: 'all', caps: ['project.view'] }, { ok: false });
	if (role._status >= 400) console.log('  (no extra role: ' + role.error + ')');
});

/** What the door shows. */
export function door() {
	const u = (k) => `/projects/${pr[k].id}`, v = (k, x) => `${u(k)}/versions/${pr[k].v[x]}`;
	const person = (p, group, who, say, go = '/', more = {}) => ({ name: p.name, email: p.email, group, who, say, go, ...more });
	const as = (p, label, go) => ({ email: p.email, label, go });
	return {
		people: [
			person(lena, 'Xperienz, the studio', 'Lead', 'Everything that needs her, on one page.'),
			person(meera, 'Xperienz, the studio', 'Artist', 'Her work: fixes, dates, uploads.', '/', { phone: '+447700900103' }),
			person(arjun, 'Xperienz, the studio', 'Artist', 'The films and the 3D.'),
			person(kavya, 'Xperienz, the studio', 'Freelancer', 'Sees only her project. Her access ends soon.'),
			person(asha, 'Xperienz, the studio', 'Admin', 'People, roles, calendar, audit and health.'),
			person(riya, 'Clients', 'Client lead at Kestrel', 'A new version, an updated plan and a new date wait for her.', '/', { phone: '+447700900101' }),
			person(dev, 'Clients', 'Reviewer at Kestrel', 'Has two comments that are not sent yet.', v('juniper', 'h1')),
			person(sam, 'Clients', 'Client lead at Orrin', 'Has just sent eight comments on his film.', '/', { phone: '+447700900102' }),
			person(theo, 'Clients', 'Reviewer at Orrin', 'Disagrees with one of them.', v('orrin', 'f1')),
			person(nils, 'Clients', 'Client lead at Tove', 'Asked for one more round.'),
			person(ines, 'Clients', 'Client lead at Halden, not signed in yet', 'Her invitation goes out when Lena sends the plan. See her messages.', '/', { message: ines.email })
		],
		projects: [
			{ name: 'Juniper launch', client: 'Kestrel', try: 'As Riya, say yes to the new date, confirm, then open Review and turn the 3D bottle.', shows: 'The client’s side: review a still, a film and a 3D bottle, confirm the updated plan, answer a new date.', links: [as(riya, 'Riya', u('juniper')), as(dev, 'Dev', v('juniper', 'h1')), as(lena, 'Lena', u('juniper'))] },
			{ name: 'Orrin One film', client: 'Orrin', try: 'As Lena, press Give 7 to and choose Arjun. The disputed one stays.', shows: 'Eight comments just came in. Lena gives them out; one is disputed.', links: [as(lena, 'Lena', v('orrin', 'f1')), as(sam, 'Sam', v('orrin', 'f1'))] },
			{ name: 'Fig candle stills', client: 'Kestrel', try: 'As Riya, press Before, then Looks good on a change.', shows: 'Second review: before and after, seven changes made, one not. Late, with the reason.', links: [as(riya, 'Riya', v('fig', 'v2')), as(lena, 'Lena', u('fig'))] },
			{ name: 'Tove tea jar stills', client: 'Tove', try: 'As Lena, press Answer on the extra round.', shows: 'An extra round to decide; the client answered two days late.', links: [as(lena, 'Lena', u('tove')), as(nils, 'Nils', v('tove', 'v3'))] },
			{ name: 'Halden soundbar film', client: 'Halden', try: 'As Lena, press Send plan, then open Messages, choose Ines and follow her link.', shows: 'Send the plan, then look at the invitation under Messages.', links: [as(lena, 'Lena', u('halden') + '#plan')] },
			{ name: 'Cedar soap film', client: 'Kestrel', try: 'As Riya, download the film master.', shows: 'Delivered: the final files to download.', links: [as(riya, 'Riya', u('cedar')), as(lena, 'Lena', u('cedar'))] },
			{ name: 'Winter travel set', client: 'Orrin', try: 'As Lena, press Share with client: the five fixes are already ticked.', shows: 'A draft ready to share, every fix done by Meera. One approval came from a call.', links: [as(lena, 'Lena', v('travel', 's2')), as(meera, 'Meera', v('travel', 's2')), as(sam, 'Sam', u('travel'))] },
			{ name: 'Spring pilot', client: 'Tove', try: 'As Lena, open the history and export it.', shows: 'Archived, with its whole history.', links: [as(lena, 'Lena', u('spring') + '/history'), as(nils, 'Nils', u('spring'))] }
		]
	};
}
export { steps, P, pr, sql };
