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
		li.append(a, el('div', p.shows), links); ul.append(li);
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
	const names = [...new Set(mails.map((m) => m.to))].sort((a, b) => name(a).localeCompare(name(b)));
	w.replaceChildren(new Option('Everyone', ''), ...names.map((n) => new Option(name(n), n))); w.value = keep;
	draw();
}
const name = (to) => { const p = status.people.find((x) => x.email === to || x.phone === to); return p ? `${p.name} (${to})` : to; };
// A sign-in code's template is Meta's own, so its text is not in the product.
const text = (m) => m.text || (m.template === 'xp_sign_in_code' ? `${m.params[0]} is your verification code.` : /invit/.test(m.template) ? `Hi, ${m.params[0]} invited you to the Xperienz studio portal. ${m.params.slice(1).join(' ')}` : (m.params || []).join('\n'));
function draw() {
	const w = $('who').value, rows = mails.filter((m) => !w || m.to === w);
	$('list').replaceChildren(...rows.map((m) => {
		const li = el('li'), b = el('button'); b.type = 'button'; b.setAttribute('aria-current', String(chosen === m.id));
		b.append(el('b', m.kind === 'email' ? m.subject : text(m).slice(0, 80)), el('span', `${m.kind === 'email' ? 'Email' : 'WhatsApp'} to ${name(m.to)}`), el('span', when(m.at)));
		b.onclick = () => { chosen = m.id; show(m); draw(); }; li.append(b); return li;
	}));
	if (!rows.length) $('list').append(el('li', 'No messages yet.', 'quiet'));
}
function links(m) { return [...new Set((m.text || '').match(/http:\/\/localhost:8088\/[^\s>)"]*/g) || [])].filter((u) => !u.includes('unsubscribe')); }
function show(m) {
	const o = $('one'); o.replaceChildren(el('h2', m.kind === 'email' ? m.subject : 'WhatsApp message'), el('p', `To ${name(m.to)}, ${when(m.at)}`, 'meta'));
	const go = (u) => { const b = el('button', 'Open', 'open'); b.type = 'button'; b.setAttribute('aria-label', 'Open the link of this message'); b.onclick = () => window.open(u, 'xperienz-demo-app'); return b; };
	if (m.kind === 'email') {
		if (m.html) { const f = el('iframe'); f.title = 'The email'; f.sandbox = 'allow-popups allow-popups-to-escape-sandbox'; f.src = URL.createObjectURL(new Blob([m.html.replace(/<head>/i, '<head><base target="xperienz-demo-app">')], { type: 'text/html;charset=utf-8' })); o.append(f); }
		else { const p = el('p', m.text); p.style.whiteSpace = 'pre-wrap'; o.append(p); const l = links(m)[0]; if (l) o.append(go(l)); }
	} else {
		o.append(el('div', text(m), 'bubble'));
		const u = m.url_suffix ? `/n/${m.url_suffix}` : (m.params || []).find((p) => /^http:\/\/localhost/.test(p)); if (u) o.append(go(u));
	}
}
function tab(t) { for (const b of document.querySelectorAll('[data-tab]')) { const on = b.dataset.tab === t; b.setAttribute('aria-pressed', String(on)); $(b.dataset.tab).hidden = !on; } history.replaceState(null, '', t === 'people' ? '/demo/' : '#' + t); }
for (const b of document.querySelectorAll('[data-tab]')) b.onclick = () => tab(b.dataset.tab);
$('who').onchange = draw;
(async () => {
	if (location.hash === '#messages') tab('messages');
	for (;;) { const r = await fetch('data/status.json', { cache: 'no-store' }).catch(() => null); if (r?.ok) { status = await r.json(); break; } $('groups').replaceChildren(el('p', 'The demo world is not ready yet. Run demo\\reset.cmd if this stays.')); await new Promise((f) => setTimeout(f, 3000)); }
	people(); await read(); setInterval(read, 3000);
})();
