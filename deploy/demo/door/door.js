// The demo door: signs in as a sample person and shows the captured messages. Not part of the product.
const $ = (id) => document.getElementById(id);
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; return e; };
const when = (iso) => new Date(iso).toLocaleString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', timeZone: 'Asia/Kolkata' });
let status = { people: [], projects: [] };

async function enter(email, path) {
	$('problem').hidden = true;
	const r = await fetch('/api/test/sign-in-as', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email }) }).catch(() => null);
	if (r?.ok) return window.open(path || '/', 'xperienz-demo-app');
	$('problem').textContent = r?.status === 404 ? 'This person has not accepted their invitation yet. Open their invitation under Messages.' : 'The demo is still starting. Try again in a few seconds.';
	$('problem').hidden = false;
	scrollTo(0, 0);
}

function card(p) {
	const b = el('button', '', 'card'); b.type = 'button'; b.dataset.email = p.email; b.dataset.go = p.go;
	b.append(el('b', p.name), el('span', p.who), el('span', p.say, 'say'));
	b.onclick = () => (p.message ? (tab('messages'), ($('who').value = p.message), draw()) : enter(p.email, p.go));
	return b;
}
function people() {
	const box = $('groups'); box.replaceChildren();
	for (const g of [...new Set(status.people.map((p) => p.group))]) {
		box.append(el('h2', g)); const c = el('div', '', 'cards'); c.append(...status.people.filter((p) => p.group === g).map(card)); box.append(c);
	}
	box.append(el('h2', 'What each project shows'));
	const ul = el('ul', '', 'projects');
	for (const p of status.projects) {
		const li = el('li'), a = el('div'); a.append(el('b', p.name), el('small', p.client)); const links = el('div', '', 'links');
		for (const l of p.links) { const b = el('button', l.label); b.type = 'button'; b.dataset.email = l.email; b.dataset.go = l.go; b.setAttribute('aria-label', `${p.name}: open as ${l.label}`); b.onclick = () => enter(l.email, l.go); links.append(b); }
		const what = el('div', p.shows); if (p.try) what.append(el('span', `Try this: ${p.try}`, 'try')); li.append(a, what, links); ul.append(li);
	}
	box.append(ul);
	$('reset').textContent = status.reset_at ? `Last reset: ${when(status.reset_at)} (IST).` : '';
}

let mails = [], chosen = null, raw = '';
async function read() {
	const r = await fetch('data/messages.jsonl', { cache: 'no-store' }).catch(() => null);
	if (!r) return;
	const t = r.ok ? await r.text() : '';
	if (t === raw) return;
	raw = t;
	mails = t.split('\n').filter(Boolean).flatMap((l, i) => { try { return [{ ...JSON.parse(l), id: i }]; } catch { return []; } }).sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : b.id - a.id));
	$('count').textContent = mails.length || '';
	const w = $('who'), keep = w.value;
	// One entry per person, with their email and WhatsApp together, also before their first message.
	const known = (to) => status.people.some((p) => p.email === to || p.phone === to);
	const others = [...new Set(mails.map((m) => m.to))].filter((to) => !known(to));
	w.replaceChildren(new Option('Everyone', ''), ...status.people.map((p) => new Option(p.name, p.email)), ...others.map((to) => new Option(to, to))); w.value = keep;
	draw();
}
const name = (to) => { const p = status.people.find((x) => x.email === to || x.phone === to); return p ? `${p.name} (${to})` : to; };
// The server renders WhatsApp texts from the product's own templates; "text" is only missing for an unknown one.
const text = (m) => m.text || (m.params || []).join(' / ');
/** The six digits of a sign-in message. */
const codeOf = (m) => (m.template === 'xp_sign_in_code' ? m.params?.[0] : /code/i.test(m.subject || '') && /\b(\d{6})\b/.exec(`${m.subject} ${m.text}`)?.[1]) || null;
function newestCode() {
	const m = mails.find(codeOf), fresh = m && Date.now() - Date.parse(m.at) < 10 * 60000, p = $('code');
	p.hidden = !fresh; if (!fresh) return;
	p.replaceChildren(el('span', 'Newest sign-in code'), el('b', codeOf(m)), el('span', `for ${name(m.to)}, ${when(m.at)}`));
}
function draw() {
	newestCode();
	const w = $('who').value, p = status.people.find((x) => x.email === w), rows = mails.filter((m) => !w || m.to === w || (p?.phone && m.to === p.phone));
	$('list').replaceChildren(...rows.map((m) => {
		const li = el('li'), b = el('button'); b.type = 'button'; b.setAttribute('aria-current', String(chosen === m.id));
		b.append(el('b', m.kind === 'email' ? m.subject : text(m).slice(0, 80)), el('span', `${m.kind === 'email' ? 'Email' : 'WhatsApp'} to ${name(m.to)}`), el('span', when(m.at)));
		b.onclick = () => { chosen = m.id; show(m); draw(); }; li.append(b); return li;
	}));
	if (!rows.length) $('list').append(el('li', 'No messages yet.', 'quiet'));
}
const links = (m) => [...new Set((m.text || '').match(/http:\/\/localhost:8088\/[^\s>)"]*/g) || [])].filter((u) => !u.includes('unsubscribe'));
/** Opens a message's link in the app tab, as its reader would: whoever else is signed in is signed out first. */
async function follow(m, url) {
	const u = new URL(url, location.href); if (u.origin !== location.origin) return;
	const w = window.open('about:blank', 'xperienz-demo-app');
	const p = status.people.find((x) => x.email === m.to || x.phone === m.to);
	if (!u.pathname.startsWith('/unsubscribe')) {
		const me = await fetch('/api/me').then((r) => (r.ok ? r.json() : null)).catch(() => null);
		if (me && me.display_name !== p?.name) await fetch('/api/auth/sign-out', { method: 'POST' }).catch(() => null);
	}
	// A page that differs only in #plan would not load again, so always start from a blank one.
	if (w) w.location.replace(u.href);
}
function show(m) {
	const o = $('one'); o.replaceChildren(el('h2', m.kind === 'email' ? m.subject : 'WhatsApp message'), el('p', `To ${name(m.to)}, ${when(m.at)}`, 'meta'));
	const go = (u) => { const b = el('button', 'Open', 'open'); b.type = 'button'; b.setAttribute('aria-label', 'Open the link of this message'); b.onclick = () => follow(m, u); return b; };
	if (codeOf(m)) o.append(el('div', codeOf(m), 'big'));
	if (m.kind === 'email' && m.html) {
		// Scripts stay off; same-origin lets this page take over the clicks on links.
		const f = el('iframe'); f.title = 'The email'; f.sandbox = 'allow-same-origin';
		f.src = URL.createObjectURL(new Blob(['<base target="xperienz-demo-app"><style>body{font-family:Arial,Helvetica,sans-serif;margin:20px}</style>' + m.html], { type: 'text/html;charset=utf-8' }));
		f.onload = () => f.contentDocument.addEventListener('click', (e) => { const a = e.target.closest?.('a[href]'); if (a) { e.preventDefault(); follow(m, a.href); } });
		o.append(f);
	} else if (m.kind === 'email') { o.append(el('p', m.text, 'plain')); const l = links(m)[0]; if (l) o.append(go(l)); }
	else {
		o.append(el('div', text(m), 'bubble'));
		const u = m.link || (m.url_suffix ? `/n/${m.url_suffix}` : (m.params || []).find((p) => /^http:\/\/localhost/.test(p))); if (u) o.append(go(u));
	}
}
// Deliver now (the endpoint exists only in the demo's own server)
fetch('/api/demo/waiting').then((r) => { $('wait').hidden = !r.ok; }).catch(() => {});
$('deliver').onclick = async () => {
	$('deliver').disabled = true; $('delivered').textContent = 'Delivering...';
	const r = await fetch('/api/demo/deliver', { method: 'POST' }).then((x) => (x.ok ? x.json() : null)).catch(() => null);
	$('delivered').textContent = !r ? 'That did not work. Try again.' : r.waiting ? `${r.waiting} still waiting. Try again.` : r.delivered ? `${r.delivered} delivered.` : 'Nothing was waiting.';
	$('deliver').disabled = false; read();
};
function tab(t) { for (const b of document.querySelectorAll('[data-tab]')) { const on = b.dataset.tab === t; b.setAttribute('aria-pressed', String(on)); $(b.dataset.tab).hidden = !on; } history.replaceState(null, '', t === 'people' ? '/demo/' : '#' + t); }
for (const b of document.querySelectorAll('[data-tab]')) b.onclick = () => tab(b.dataset.tab);
$('who').onchange = draw;
(async () => {
	if (location.hash === '#messages') tab('messages');
	for (;;) { const r = await fetch('data/status.json', { cache: 'no-store' }).catch(() => null); if (r?.ok) { status = await r.json(); break; } $('groups').replaceChildren(el('p', 'The demo world is not ready yet. Run demo\\reset.cmd if this stays.')); await new Promise((f) => setTimeout(f, 3000)); }
	people(); await read(); setInterval(() => { read(); newestCode(); }, 3000);
})();
