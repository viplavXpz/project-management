/**
 * The world of the sales crawl (`sales-crawl.spec.ts`) and the helpers it shares with the sales
 * flow specs (`sales-flows*.spec.ts`).
 *
 * `crawlWorld` starts from the UX world (`POST /api/test/ux-world`: the sales manager Lata, the
 * SDRs Ravi and Rina, the Admin who takes leads Nisha, two leads Ravi called today, two WhatsApp
 * threads waiting for him, two parked leads and a finished import) and adds, through the API as
 * the people themselves, one lead in each state a lead page can be in:
 *
 * - fresh: untouched;
 * - history: two notes, a Call back for tomorrow, a call today and a WhatsApp from the lead;
 * - meeting: a meeting booked on Ravi's (fake) Google calendar, status Meeting scheduled;
 * - closed: Not interested;
 * - dnc: marked do not contact;
 * - no number: an Orbit Bikes lead moved to Ravi, its number removed;
 * - booked: an Orbit Bikes lead Ravi set to DC, gone to the closer (Lata): Ravi reads it under
 *   "Booked by me";
 * - an import of three rows that wait for a decision (same name at the same company).
 *
 * The slow parts (the meeting, the DC hand-off, the import) are made only when a screen needs
 * them. A step that fails does not stop the crawl: it is kept in `problems`, and the screens that
 * need it report it.
 *
 * Nothing leaves this machine: Google is the API's fake (`SALES_GOOGLE_FAKE=1`), WhatsApp the fake
 * sender, and `localOnly` refuses every request to another host.
 */
import { expect, type APIRequestContext, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { signInAs } from './sales-helpers';
import { API } from './stack';
import { uxWorld, type UxPerson, type UxWorld } from './ux-world';

export type Need = 'meeting' | 'booked' | 'import';

interface FixturePerson {
	id: string;
	name: string;
	company_id: string;
	owner_id: string | null;
	phone: string;
}

export interface CrawlWorld {
	ux: UxWorld;
	/** The studio's day (IST), `YYYY-MM-DD`. */
	today: string;
	who: { sdr: UxPerson; sdrB: UxPerson; manager: UxPerson; admin: UxPerson };
	leads: {
		fresh: string;
		history: string;
		meeting: string;
		closed: string;
		dnc: string;
		noNumber: string;
		booked: string;
		/** One of the Admin who takes leads' own (Tidal Watches). */
		adminsOwn: string | null;
	};
	/** Brightleaf Appliances, Ravi's company. */
	company: string;
	/** The import whose three rows wait for a decision (with the `import` need). */
	reviewImport: string | null;
	/** The finished import of the UX world. */
	doneImport: string;
	/** Setup steps that did not work, in plain words. */
	problems: string[];
}

// ---------------------------------------------------------------------------------------------
// Small helpers the specs share
// ---------------------------------------------------------------------------------------------

export async function hydrated(page: Page, timeout = 20_000) {
	await page.locator('html[data-hydrated]').waitFor({ timeout });
}

/** The top-up Today asks for when opened: "not now", so the lists stay the fixture's (CLAUDE.md). */
export async function noTopUp(page: Page) {
	await page.route('**/api/sales/today/top-up', (r) =>
		r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ queued: false }) })
	);
}

/** The phone dialler is not there in a test browser: stop a `tel:` link. */
export async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement | null)?.closest?.('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

/** What a page copies is kept on the page (`window.__copied`), whatever the clipboard allows. */
export async function catchCopies(page: Page) {
	await page.addInitScript(() => {
		const w = window as unknown as { __copied?: string };
		const clip = navigator.clipboard;
		if (!clip) return;
		const write = clip.writeText?.bind(clip);
		Object.defineProperty(clip, 'writeText', {
			configurable: true,
			value: async (text: string) => {
				w.__copied = text;
				try {
					await write?.(text);
				} catch {
					// The page's own copy still counts: the text is what is checked.
				}
			}
		});
	});
}

/** The studio's day (India), `n` days on, `YYYY-MM-DD`. */
export function istDay(n = 0): string {
	const d = new Date(Date.now() + n * 86_400_000);
	return new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

/** `HH:MM` in India on `ymd`, as an instant. */
export function istInstant(ymd: string, hhmm: string): string {
	return new Date(`${ymd}T${hhmm}:00+05:30`).toISOString();
}

const E2E_META_SECRET = 'e2e-only-meta-app-secret-0123456789abcdef';
let waCounter = 0;

/** Meta sends a text from `phone` (E.164) to the shared number, signed as Meta signs it. */
export async function incomingWhatsApp(request: APIRequestContext, phone: string, text: string) {
	waCounter += 1;
	const body = JSON.stringify({
		object: 'whatsapp_business_account',
		entry: [
			{
				changes: [
					{
						field: 'messages',
						value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.e2e.crawl.${Date.now()}.${waCounter}`, type: 'text', text: { body: text } }] }
					}
				]
			}
		]
	});
	const signature = `sha256=${createHmac('sha256', E2E_META_SECRET).update(body).digest('hex')}`;
	const res = await request.post(`${API}/api/hooks/whatsapp`, {
		data: body,
		headers: { 'content-type': 'application/json', 'x-hub-signature-256': signature }
	});
	expect(res.status(), 'the signed WhatsApp webhook is taken').toBe(200);
}

/** One API call as whoever is signed in on `page`; answers the status and the body. */
export async function call(page: Page, method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, data?: unknown) {
	const res = await page.request.fetch(path, { method, data, maxRedirects: 0, failOnStatusCode: false });
	const text = await res.text();
	let json: unknown = null;
	try {
		json = text ? JSON.parse(text) : null;
	} catch {
		json = null;
	}
	return { status: res.status(), ok: res.ok(), text, json: json as Record<string, unknown> | null };
}

/**
 * Connect the signed-in person's Google, without any page: our own `/connect` sets the state
 * cookie and answers the trip to Google's consent page, which is never taken; our callback is then
 * called as Google would call it (the fake's code is the account's address).
 */
export async function connectGoogle(page: Page, account: string): Promise<string | null> {
	const start = await page.request.get('/api/sales/google/connect?return_to=%2Fsales%2Ftoday', { maxRedirects: 0, failOnStatusCode: false });
	const to = start.headers()['location'] ?? '';
	if (!to.startsWith('https://accounts.google.com/')) return `Connect Google answered ${start.status()} ${to || (await start.text()).slice(0, 120)}`;
	const state = new URL(to).searchParams.get('state') ?? '';
	const back = await page.request.get(`/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}`, {
		maxRedirects: 0,
		failOnStatusCode: false
	});
	if (back.status() >= 400) return `the Google callback answered ${back.status()}: ${(await back.text()).slice(0, 160)}`;
	const now = await call(page, 'GET', '/api/sales/google');
	return now.json?.state === 'connected' ? null : `Google is ${String(now.json?.state ?? now.status)} after connecting`;
}

/** A person as the API shows it to whoever is signed in. */
export async function person(page: Page, id: string) {
	const r = await call(page, 'GET', `/api/sales/people/${id}`);
	return r.json as {
		id: string;
		status: string;
		updated_at: string;
		read_only?: boolean;
		owner_id?: string | null;
		follow_up_on: string | null;
		follow_up_time: string | null;
		follow_up_action?: string | null;
		meeting_at: string | null;
		meeting_id?: string | null;
		phones: { id: string; e164: string; is_main: boolean }[];
	};
}

/** Set a status as the signed-in person; a closed status that asks for a reason gets one. */
export async function setStatus(page: Page, id: string, body: Record<string, unknown>): Promise<string | null> {
	let r = await call(page, 'POST', `/api/sales/people/${id}/status`, body);
	if (r.status === 422 && r.text.includes('reason_required')) r = await call(page, 'POST', `/api/sales/people/${id}/status`, { ...body, lost_reason: 'Not now' });
	return r.ok ? null : `status ${String(body.code)} on ${id}: ${r.status} ${r.text.slice(0, 160)}`;
}

// ---------------------------------------------------------------------------------------------
// The import that waits for a decision
// ---------------------------------------------------------------------------------------------

const SHEET_HEADER =
	'Date,Data Source,Lead Category,Location,Segment,SubSegment,Company name,KDM Name,Designation,Contact No,Corporate Ph no,Email Id,KDM LinkedIn Profile,Co Website,Call Date,Latest Call Date,Follow Up Date,Status,SDR Remarks,Meeting Date,Meeting Time,Meeting Remarks,Assignee';

/**
 * Three rows of the old sheet's columns, each a person the fixture already has at Brightleaf
 * Appliances (same name, same company) with another number: each waits for a decision (merge,
 * add as new, or leave out).
 */
export function reviewSheet(): Buffer {
	const rows = [
		['Anita Rao', '98765 09011', 'anita.second@brightleaf.example'],
		['Rohan Shah', '98765 09012', 'rohan.second@brightleaf.example'],
		['Priya Nair', '98765 09013', 'priya.second@brightleaf.example']
	].map(([name, phone, email]) => `12/11/2026,Sheet C,Retail,"Pune, Maharashtra, India",Retail,Home,Brightleaf Appliances Pvt Ltd,${name},Head of Sales,${phone},,${email},,,,,,,,,,,`);
	return Buffer.from([SHEET_HEADER, ...rows].join('\n') + '\n', 'utf8');
}

/** As the signed-in importer: preview the sheet, start it, wait until it is done. */
export async function importSheet(page: Page, sheet: Buffer, listName: string): Promise<{ id: string | null; problem: string | null }> {
	const preview = await page.request.post('/api/sales/imports/preview?file_name=crawl-review.csv', {
		data: sheet,
		headers: { 'content-type': 'application/octet-stream' },
		failOnStatusCode: false
	});
	if (!preview.ok()) return { id: null, problem: `import preview: ${preview.status()} ${(await preview.text()).slice(0, 160)}` };
	const p = (await preview.json()) as { token: string; columns: { target: string | null }[] };
	const started = await call(page, 'POST', '/api/sales/imports', {
		token: p.token,
		list_name: listName,
		mapping: p.columns.map((c) => c.target),
		keep_without_number: false,
		market: 'india'
	});
	const id = (started.json?.id as string | undefined) ?? null;
	if (!started.ok || !id) return { id: null, problem: `import start: ${started.status} ${started.text.slice(0, 160)}` };
	for (let i = 0; i < 60; i++) {
		const job = await call(page, 'GET', `/api/sales/imports/${id}`);
		const state = (job.json?.state ?? (job.json?.job as { state?: string } | undefined)?.state) as string | undefined;
		if (state === 'done') return { id, problem: null };
		if (state === 'failed' || state === 'undone') return { id, problem: `the import ended ${state}` };
		await page.waitForTimeout(500);
	}
	return { id, problem: 'the import did not finish in 30 s' };
}

// ---------------------------------------------------------------------------------------------
// The world
// ---------------------------------------------------------------------------------------------

/**
 * Build the crawl's world. Signs people in on `page` as it goes; sign the crawling person in
 * afterwards.
 */
export async function crawlWorld(page: Page, request: APIRequestContext, needs: Need[] = []): Promise<CrawlWorld> {
	const ux = await uxWorld(request);
	const problems: string[] = [];
	const sales = ux.fixtures.sales as unknown as {
		people: FixturePerson[];
		companies: { id: string; name: string }[];
		lists: { hot: string; cold: string };
	};
	const sdr = ux.people.rep;
	const manager = ux.people.sales_lead;
	const mine = sales.people.filter((p) => p.owner_id === sdr.id);
	const companyId = (name: string) => sales.companies.find((c) => c.name === name)?.id ?? '';
	const orbit = sales.people.filter((p) => p.company_id === companyId('Orbit Bikes'));
	const tidal = sales.people.filter((p) => p.company_id === companyId('Tidal Watches'));
	if (mine.length < 8 || orbit.length < 2) throw new Error('the sales fixture changed: Ravi has 8 leads and Orbit Bikes 3 people');
	const need = (n: Need) => needs.includes(n);
	const step = (what: string, problem: string | null | undefined) => {
		if (problem) problems.push(`${what}: ${problem}`);
	};

	// The UX world's own: mine[0], mine[1] called today; mine[2], mine[3] wrote on WhatsApp;
	// mine[4] untouched (its `sales_person`); mine[7] parked.
	const leads = {
		fresh: ux.detail.sales_person,
		history: mine[0].id,
		meeting: mine[5].id,
		closed: mine[6].id,
		dnc: mine[1].id,
		noNumber: orbit[0].id,
		booked: orbit[1].id,
		adminsOwn: tidal[0]?.id ?? null
	};

	// ---- The sales manager: Orbit Bikes' people go to Ravi; the closer is the manager ----
	await signInAs(page, manager.email);
	const moved = await call(page, 'POST', '/api/sales/assign', { person_ids: orbit.map((p) => p.id), company_ids: [], to: sdr.id });
	step('moving Orbit Bikes to Ravi', moved.ok ? null : `${moved.status} ${moved.text.slice(0, 160)}`);
	if (need('booked')) {
		const now = await call(page, 'GET', '/api/sales/settings/follow-ups');
		const put = await call(page, 'PUT', '/api/sales/settings/follow-ups', { ...(now.json ?? {}), closer_id: manager.id });
		step('making the manager the closer', put.ok ? null : `${put.status} ${put.text.slice(0, 160)}`);
	}
	let reviewImport: string | null = null;
	if (need('import')) {
		const made = await importSheet(page, reviewSheet(), 'Crawl review sheet');
		reviewImport = made.id;
		step('the import with rows to decide', made.problem);
	}

	// ---- Ravi: his leads' states ----
	await signInAs(page, sdr.email);
	step('connecting Ravi’s Google', await connectGoogle(page, sdr.email));
	for (const text of ['Asked for the price list.', 'Prefers WhatsApp to calls.']) {
		const r = await call(page, 'POST', `/api/sales/people/${leads.history}/notes`, { text });
		step('a note on the lead with history', r.ok ? null : `${r.status} ${r.text.slice(0, 120)}`);
	}
	step('Call back on the lead with history', await setStatus(page, leads.history, { code: 'CB', follow_up_on: istDay(1) }));
	await incomingWhatsApp(request, mine[0].phone, 'Can you send the showreel?');
	step('Not interested on the closed lead', await setStatus(page, leads.closed, { code: 'NI' }));
	{
		const p = await person(page, leads.dnc);
		const r = await call(page, 'PATCH', `/api/sales/people/${leads.dnc}`, { updated_at: p.updated_at, do_not_contact: true });
		step('do not contact', r.ok ? null : `${r.status} ${r.text.slice(0, 120)}`);
	}
	{
		const p = await person(page, leads.noNumber);
		for (const ph of p?.phones ?? []) {
			const r = await call(page, 'DELETE', `/api/sales/people/${leads.noNumber}/phones/${ph.id}`);
			step('removing the number', r.ok ? null : `${r.status} ${r.text.slice(0, 120)}`);
		}
	}
	if (need('meeting')) {
		const at = istInstant(istDay(1), '11:00');
		// The client is always invited (23 Dec): a lead with no email gets one with the booking.
		const before = await call(page, 'GET', `/api/sales/meetings?person_id=${leads.meeting}`);
		const hasEmail = !!(before.json as { person_email?: string | null } | null)?.person_email;
		const r = await call(page, 'POST', '/api/sales/meetings', { person_id: leads.meeting, at, minutes: 30, team_user_ids: [], ...(hasEmail ? {} : { email: 'meeting.lead@lead.example' }) });
		step('booking the meeting', r.ok ? null : `${r.status} ${r.text.slice(0, 160)}`);
		const p = await person(page, leads.meeting);
		if (p?.status !== 'MS') step('Meeting scheduled', await setStatus(page, leads.meeting, { code: 'MS', meeting_at: at, email: 'client@example.test' }));
	}
	if (need('booked')) {
		step('DC on the booked lead', await setStatus(page, leads.booked, { code: 'DC' }));
		let readOnly = false;
		for (let i = 0; i < 60 && !readOnly; i++) {
			readOnly = (await person(page, leads.booked))?.read_only === true;
			if (!readOnly) await page.waitForTimeout(500);
		}
		step('the DC lead going to the closer', readOnly ? null : 'still Ravi’s to change after 30 s');
	}

	return {
		ux,
		today: ux.today,
		who: { sdr, sdrB: ux.people.rep_b, manager, admin: ux.people.admin_takes_leads },
		leads,
		company: companyId('Brightleaf Appliances'),
		reviewImport,
		doneImport: ux.detail.sales_import,
		problems
	};
}
