/**
 * Sales CRM Wave 2 browser QA pass (plan 10, Task I4 step 2): the journeys J1-J5 of Task I3 step 3,
 * each at desktop (1280x800) and phone (390x844) width, with a full-page screenshot at every main
 * step and axe on every sales page visited. Calls, WhatsApp and Google run on the test build's
 * fakes. Findings are recorded (screenshots, axe results, focus and sideways-scroll notes) in
 * QA_OUT as one JSON file per journey and width; the checks that a step worked are soft where the
 * journey can go on without them, so one run shows as much as it can.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { pickDate, pickOption } from './controls';
import { bottomBar, countName, goTo, itemName, mainNav } from './nav';
import { salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

// Run by the QA pass only (SALES_QA=1): a full-suite run from this checkout skips it.
test.skip(!process.env.SALES_QA, 'the browser QA pass runs this with SALES_QA=1');
test.use({ baseURL: WEB, actionTimeout: 20_000, navigationTimeout: 45_000 });
test.describe.configure({ timeout: 240_000 });

const OUT = process.env.QA_OUT ?? 'test-results/sales-qa';
mkdirSync(OUT, { recursive: true });

const SIZES = {
	desktop: { width: 1280, height: 800 },
	phone: { width: 390, height: 844 }
} as const;
type Size = keyof typeof SIZES;

const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];
const E2E_META_SECRET = 'e2e-only-meta-app-secret-0123456789abcdef';
const SHEET = fileURLToPath(new URL('../../../crates/api/tests/fixtures/sales/old_sheet_30.csv', import.meta.url));

interface Seed {
	admin_email: string;
	artist_email: string;
	client_email: string;
}

interface AxeHit {
	page: string;
	url: string;
	rule: string;
	impact: string | null | undefined;
	tags: string[];
	count: number;
	help: string;
	targets: string[];
}

/** What one journey at one width saw. */
class Recorder {
	n = 0;
	shots: { file: string; url: string; focus: string; overflowX: boolean; note?: string }[] = [];
	axe: AxeHit[] = [];
	axePages: string[] = [];
	notes: string[] = [];
	constructor(
		readonly journey: string,
		readonly size: Size
	) {}

	note(text: string) {
		this.notes.push(text);
	}

	async shot(page: Page, name: string, note?: string) {
		this.n += 1;
		const file = `${this.journey}-${this.size}-${String(this.n).padStart(2, '0')}-${name}.png`;
		// Let toasts and transitions settle a moment.
		await page.waitForTimeout(300);
		await page.screenshot({ path: `${OUT}/${file}`, fullPage: true });
		const info = await page.evaluate(() => {
			const a = document.activeElement as HTMLElement | null;
			const focus = !a || a === document.body
				? 'body'
				: `${a.tagName.toLowerCase()}${a.id ? '#' + a.id : ''}${a.getAttribute('data-testid') ? `[data-testid=${a.getAttribute('data-testid')}]` : ''} "${(a.getAttribute('aria-label') ?? a.textContent ?? '').trim().slice(0, 60)}"`;
			const el = document.documentElement;
			return { focus, overflowX: el.scrollWidth > el.clientWidth + 1 };
		});
		this.shots.push({ file, url: page.url().replace(WEB, ''), ...info, note });
		return file;
	}

	/** Axe on the page as it is now (once per label). */
	async check(page: Page, label: string) {
		const results = await new AxeBuilder({ page }).withTags(TAGS).analyze();
		this.axePages.push(label);
		for (const v of results.violations) {
			this.axe.push({
				page: label,
				url: page.url().replace(WEB, ''),
				rule: v.id,
				impact: v.impact,
				tags: v.tags.filter((t) => t.startsWith('wcag')),
				count: v.nodes.length,
				help: v.help,
				targets: v.nodes.slice(0, 6).map((n) => n.target.join(' ') + ' :: ' + (n.failureSummary ?? '').replace(/\s+/g, ' ').slice(0, 200))
			});
		}
	}

	write(status: string, error?: string) {
		writeFileSync(
			`${OUT}/${this.journey}-${this.size}.json`,
			JSON.stringify({ journey: this.journey, size: this.size, status, error, shots: this.shots, axePages: this.axePages, axe: this.axe, notes: this.notes }, null, 2)
		);
	}
}

/** Run a journey with its recorder, and write what it saw even when a step fails. */
function journey(id: string, title: string, body: (a: { page: Page; request: APIRequestContext; rec: Recorder; size: Size; browser: import('@playwright/test').Browser; seed: Seed; f: SalesFixture }) => Promise<void>) {
	for (const size of Object.keys(SIZES) as Size[]) {
		test(`${id} ${title} (${size})`, async ({ page, request, browser, context }) => {
			await context.grantPermissions(['clipboard-read', 'clipboard-write']);
			// Never a live provider from the browser.
			await context.route(/^https:\/\/([a-z0-9-]+\.)*(google|googleapis|exotel|facebook)\.com\//, (r) => r.abort());
			const rec = new Recorder(id, size);
			await page.setViewportSize(SIZES[size]);
			page.on('response', (r) => {
				if (r.status() === 404 && r.request().resourceType() !== 'document') rec.note(`HTTP 404 from ${r.request().method()} ${r.url().replace(WEB, '')}`);
				if (r.status() >= 500) rec.note(`HTTP ${r.status()} from ${r.request().method()} ${r.url().replace(WEB, '')}`);
			});
			page.on('console', (m) => {
				if (m.type() === 'error') rec.note(`console error on ${page.url().replace(WEB, '')}: ${m.text().slice(0, 200)}`);
			});
			const seedRes = await request.post(`${API}/api/test/seed`);
			expect(seedRes.ok(), 'the test seed must succeed').toBeTruthy();
			const seed = (await seedRes.json()) as Seed;
			const f = await salesFixture(request);
			try {
				await body({ page, request, rec, size, browser, seed, f });
				const soft = test.info().errors.map((e) => e.message ?? '').join('\n---\n');
				rec.write(soft ? 'soft-failures' : 'pass', soft || undefined);
			} catch (e) {
				try {
					await page.screenshot({ path: `${OUT}/${id}-${size}-FAIL.png`, fullPage: true });
				} catch {
					/* the page may be gone */
				}
				rec.write('fail', String((e as Error)?.stack ?? e));
				throw e;
			}
		});
	}
}

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** The fake calling provider. */
async function fakeCalls(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/calls/fake`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
	return res.json();
}

/** Exotel's browser SDK, replaced: registers at once; `window.__ring(sid, number)` rings. */
async function fakeSoftphone(page: Page) {
	await page.addInitScript(() => {
		type Cb = (o: { callSid?: string }, event: string, phone?: string) => void;
		const w = window as unknown as Record<string, unknown>;
		let onCall: Cb = () => {};
		const call = {
			Answer: () => setTimeout(() => onCall({}, 'connected'), 50),
			Hangup: () => setTimeout(() => onCall({}, 'callEnded'), 50),
			Mute: () => {},
			UnMute: () => {},
			sendDTMF: () => {}
		};
		class ExotelWebClient {
			initWebrtc(_a: unknown, reg: (s: string) => void, c: Cb) {
				onCall = c;
				setTimeout(() => reg('registered'), 50);
				return true;
			}
			DoRegister() {
				return true;
			}
			UnRegister() {}
			getCall() {
				return call;
			}
		}
		w.exotelSDK = { ExotelWebClient };
		w.__ring = (sid: string, number: string) => onCall({ callSid: sid }, 'incoming', number);
	});
}

/** No dialler in a test browser. */
async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement).closest('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

/**
 * Google's consent, without the browser ever reaching Google: ask our connect endpoint where it
 * would send the browser, take its state, and come back to our callback as Google would.
 */
async function connectGoogle(page: Page, account: string, returnTo: string) {
	const res = await page.request.get(`/api/sales/google/connect?return_to=${encodeURIComponent(returnTo)}`, { maxRedirects: 0 });
	expect([302, 303, 307]).toContain(res.status());
	const location = res.headers()['location'] ?? '';
	const state = new URL(location, WEB).searchParams.get('state') ?? '';
	expect(state, 'the connect endpoint gives a state').not.toBe('');
	await page.goto(`/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}`);
}

async function devGoogle(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/google`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
}

let counter = 0;
/** Meta sends a text from `phone` to the shared number, signed as Meta signs it. */
async function whatsappIn(request: APIRequestContext, phone: string, text: string) {
	counter += 1;
	const body = JSON.stringify({
		object: 'whatsapp_business_account',
		entry: [
			{
				changes: [
					{
						field: 'messages',
						value: { messages: [{ from: phone.replace(/\D/g, ''), id: `wamid.qa.${Date.now()}.${counter}`, type: 'text', text: { body: text } }] }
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
	expect(res.status()).toBe(200);
}

/** YYYY-MM-DD in a zone, `days` from today. */
function dayIn(zone: string, days = 0): string {
	const d = new Date(Date.now() + days * 86_400_000);
	return new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

/** The WhatsApp messages: the Inbox's thread, or on the lead's page the Activity list that holds them. */
const waThread = (page: Page) => page.getByTestId('wa-thread').or(page.getByTestId('activity'));

const personIdOf = (page: Page) => page.url().split('?')[0].split('/').pop()!;

/** Press the page's main Call button: "Call" (browser calling) or "Call from my phone". On a phone
 *  the lead's bar shows just "Call", with the full words as its name. */
async function startCall(page: Page): Promise<'browser' | 'phone'> {
	const main = page.getByTestId('call-main');
	await expect(main).toBeVisible();
	const words = ((await main.getAttribute('aria-label')) ?? (await main.innerText())).trim();
	const phone = /^Call from my phone/.test(words);
	await main.click();
	return phone ? 'phone' : 'browser';
}

/** A browser call through the fakes that ends as `status`. */
async function browserCall(page: Page, request: APIRequestContext, status: 'no-answer' | 'completed') {
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	// Our own leg rings once the server has answered "started" (see the race probe below).
	await expect(card).toHaveAttribute('data-phase', 'ringing');
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toContainText('On call');
	const callId = await page.evaluate(async () => {
		const r = await fetch('/api/sales/people/' + location.pathname.split('/').pop() + '/calls');
		return ((await r.json()) as { calls: { id: string }[] }).calls[0].id;
	});
	await fakeCalls(request, {
		action: 'details',
		call_id: callId,
		status,
		talk_s: status === 'completed' ? 134 : 0,
		duration_s: status === 'completed' ? 150 : 20
	});
	return card;
}

// ---------------------------------------------------------------------------------------------
// J1 A rep's day
// ---------------------------------------------------------------------------------------------
journey('J1', "a rep's day", async ({ page, request, rec, size, f }) => {
	await fakeSoftphone(page);
	await noDialler(page);
	// Calling on for rep A (fake provider); every person has an address for email.
	await fakeCalls(request, { action: 'enable', user_id: f.rep_a.id });
	for (const [i, p] of f.people.entries()) {
		await devGoogle(request, { set_email: { person_id: p.id, email: `person${i + 1}@lead.example` } });
	}

	await test.step('setup: the lead adds the brochure PDF to the Brochure template', async () => {
		await signInAs(page, f.lead.email);
		await page.goto('/settings/sales/email');
		await hydrated(page);
		// UX 1.2: a list page; a template's Edit panel holds its files (saved at once). 17 Dec: the
		// brochure is the "Brochure" email template with its PDF.
		await page.getByTestId('email-template-row').filter({ hasText: 'Brochure' }).getByRole('button', { name: 'Brochure', exact: true }).click();
		await page
			.getByTestId('email-panel')
			.getByTestId('template-file-input')
			.setInputFiles({ name: 'Xperienz brochure.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 brochure') });
		await expect(page.getByTestId('email-panel').getByTestId('template-file')).toContainText('Xperienz brochure.pdf');
	});

	await test.step('setup: rep connects Google (fake consent, the browser never leaves for Google)', async () => {
		await signInAs(page, f.rep_a.email);
		const first = f.people.find((p) => p.owner_id === f.rep_a.id)!;
		await page.goto(`/sales/people/${first.id}`);
		await hydrated(page);
		// The connect prompt lives in the Email box of Activity (and the Book meeting dialog).
		await page.getByTestId('compose-email').click();
		await expect(page.getByTestId('connect-google-button').first()).toBeVisible();
		await rec.shot(page, 'email-tab-not-connected');
		await rec.check(page, 'Person page, Email box, not connected');
		await connectGoogle(page, f.rep_a.email, `/sales/people/${first.id}`);
		await hydrated(page);
		rec.note(`after Google consent the rep is back on ${page.url().replace(WEB, '')}`);
		await rec.shot(page, 'back-from-google');
		await page.getByTestId('compose-email').click();
		await expect(page.getByTestId('email-tab')).toBeVisible();
		await expect(page.getByTestId('connect-google-button')).toHaveCount(0);
	});

	await test.step('sign in and land on Today', async () => {
		await page.goto('/');
		await expect(page).toHaveURL(/\/sales\/today$/);
		await hydrated(page);
		await expect(page.getByRole('heading', { name: 'Today', level: 1 })).toBeVisible();
		await expect.soft(page.getByTestId('today-progress')).toHaveText('0 of 50 calls');
		if (size === 'desktop') await expect.soft(page.getByTestId('phone-dock')).toContainText('Phone ready');
		await rec.shot(page, 'today');
		await rec.check(page, 'Today (rep)');
	});

	let first = '';
	let mode: 'browser' | 'phone' = 'phone';
	// UX 8.2: the button is "Open first lead" and it never dials; Call is pressed on the lead.
	await test.step('Open first lead opens the first person', async () => {
		await page.getByTestId('start-calling').click();
		// The lead opens in the calling layout (`?queue=today`, UI redesign Part 4).
		await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+(\?queue=today)?$/);
		await hydrated(page);
		first = personIdOf(page);
		await rec.shot(page, 'first-person');
		await rec.check(page, 'Person page (rep)');
	});

	await test.step('call: no answer', async () => {
		// UX 8.2: nothing dials by itself: the rep presses Call on the lead.
		mode = await startCall(page);
		rec.note(`call mode at ${size}: ${mode}`);
		if (mode === 'browser') {
			const card = await browserCall(page, request, 'no-answer');
			await rec.shot(page, 'on-call');
			await page.getByTestId('call-hang-up').click();
			const t0 = Date.now();
			await expect(page.getByTestId('outcome-form')).toBeVisible({ timeout: 30_000 });
			rec.note(`wrap-up card after hang-up (no answer) in ${Date.now() - t0} ms`);
			await expect.soft(page.getByText(/^No answer · /)).toBeVisible({ timeout: 15_000 });
			void card;
		} else {
			await expect(page.getByTestId('outcome-form')).toBeVisible();
			await page.getByTestId('toggle-no-answer').click();
		}
		await rec.shot(page, 'wrapup-no-answer');
		await rec.check(page, 'Wrap-up card, no answer');
	});

	await test.step('one click: Save and next goes to the next person', async () => {
		await page.getByTestId('wrapup-save').click();
		await expect(page.getByTestId('outcome-form')).toHaveCount(0);
		await expect(page).not.toHaveURL(new RegExp(first + '(\\?queue=today)?$'));
		await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+(\?queue=today)?$/);
		await hydrated(page);
		await rec.shot(page, 'next-person', 'after Save and next');
	});

	const second = personIdOf(page);
	const secondPerson = f.people.find((p) => p.id === second);
	rec.note(`second person: ${secondPerson?.name ?? second}`);

	await test.step('call: answered', async () => {
		mode = await startCall(page);
		if (mode === 'browser') {
			await browserCall(page, request, 'completed');
			await page.getByTestId('call-hang-up').click();
			const t0 = Date.now();
			await expect(page.getByTestId('outcome-form')).toBeVisible({ timeout: 30_000 });
			rec.note(`wrap-up card after hang-up (answered) in ${Date.now() - t0} ms`);
			await expect.soft(page.getByText(/^Call ended · /)).toBeVisible({ timeout: 15_000 });
			if (await page.getByTestId('toggle-connected').isVisible().catch(() => false)) {
				rec.note('answered call: the card still showed the No answer / Connected toggle');
				await page.getByTestId('toggle-connected').click();
			}
		} else {
			await expect(page.getByTestId('outcome-form')).toBeVisible();
			await page.getByTestId('toggle-connected').click();
		}
		await rec.shot(page, 'wrapup-connected');
		await rec.check(page, 'Wrap-up card, connected');
	});

	const card = page.getByTestId('outcome-form');
	await test.step('CB tomorrow with a remark', async () => {
		await card.getByTestId('status-CB').click();
		await card.getByTestId('chip-Tomorrow').click();
		await card.getByTestId('wrapup-remark').fill('Liked the mixer film. Call tomorrow.');
		await expect.soft(card.getByTestId('status-CB')).toHaveAttribute('aria-pressed', 'true');
		await rec.shot(page, 'cb-tomorrow');
	});

	await test.step('Email the brochure from the card', async () => {
		await card.getByTestId('email-brochure').click();
		const tab = page.getByTestId('email-tab');
		await expect(tab.getByTestId('email-file')).toContainText('Xperienz brochure.pdf');
		await tab.getByTestId('email-send').click();
		await expect(page.getByText(/Email sent to person\d+@lead\.example/)).toBeVisible();
		await rec.shot(page, 'brochure-sent');
	});

	await test.step('Book meeting from the card and copy the text', async () => {
		await card.getByTestId('book-meeting').click();
		const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
		await expect(dialog).toBeVisible();
		await rec.shot(page, 'book-meeting');
		await rec.check(page, 'Book meeting dialog');
		await dialog.getByTestId('meeting-book').click();
		const done = page.getByRole('dialog', { name: 'Meeting booked' });
		await expect(done.getByTestId('meet-link')).toHaveAttribute('href', /^https:\/\/meet\.google\.com\//);
		await done.getByTestId('meeting-copy').click();
		await expect(page.getByText('Copied')).toBeVisible();
		const copied = await page.evaluate(() => navigator.clipboard.readText()).catch(() => '');
		rec.note(`copied meeting text: ${copied}`);
		expect.soft(copied).toMatch(/meet\.google\.com/);
		await rec.shot(page, 'meeting-booked');
		await rec.check(page, 'Meeting booked dialog');
		await done.getByRole('button', { name: 'Close' }).click();
	});

	await test.step('save the connected call', async () => {
		// After a meeting, what does the card show as the status?
		const pressed = await card.locator('[aria-pressed="true"]').allTextContents();
		rec.note(`status pressed on the card after booking: ${pressed.join(',')}`);
		await rec.shot(page, 'card-after-booking');
		await card.getByTestId('wrapup-save').click();
		await expect(page.getByTestId('outcome-form')).toHaveCount(0);
		await hydrated(page);
		await rec.shot(page, 'after-save', 'after Save and next on the connected call');
	});

	await test.step('the second person: timeline', async () => {
		await page.goto(`/sales/people/${second}`);
		await hydrated(page);
		const st = (await (await page.request.get(`/api/sales/people/${second}`)).json()) as { status: string; follow_up_on: string | null; meeting_at: string | null };
		rec.note(`second person after save: status ${st.status}, follow_up_on ${st.follow_up_on}, meeting_at ${st.meeting_at}`);
		await rec.shot(page, 'second-person-timeline');
	});

	await test.step('a reply comes in: WhatsApp and email', async () => {
		const sp = f.people.find((p) => p.id === second)!;
		await whatsappIn(request, sp.phone, 'Thanks for the brochure, can we talk about pricing?');
		const idx = f.people.findIndex((p) => p.id === second);
		await devGoogle(request, {
			deliver: { mailbox: f.rep_a.email, from: `person${idx + 1}@lead.example`, subject: 'Re: Xperienz brochure', body: 'Got it, see you at the meeting.' }
		});
		const api = await page.request.get('/api/sales/inbox');
		rec.note(`GET /api/sales/inbox: HTTP ${api.status()} ${(await api.text()).slice(0, 300)}`);
		const nav = await page.goto('/sales/inbox');
		rec.note(`/sales/inbox page: HTTP ${nav?.status()}`);
		await hydrated(page);
		await page.waitForTimeout(1500);
		await rec.shot(page, 'inbox');
		const broken = await page.getByRole('heading', { name: 'Something went wrong' }).isVisible();
		rec.note(`Inbox page: ${broken ? 'ERROR PAGE (Something went wrong)' : 'loads'}`);
		expect.soft(broken, 'the Inbox page loads').toBe(false);
		if (!broken) {
			const row = page.getByTestId('inbox-row').filter({ hasText: sp.name });
			await expect(row).toBeVisible();
			// On a phone Inbox is in the bottom bar.
			const nav = size === 'phone' ? bottomBar(page) : mainNav(page);
			await expect.soft(nav.getByRole('link', { name: itemName('Inbox') })).toHaveAccessibleName(countName('Inbox', 1));
			rec.note(`inbox row text: ${(await row.innerText()).replace(/\s+/g, ' ')}`);
			await rec.check(page, 'Inbox list');
			await row.click();
			await expect(page.getByTestId('inbox-pane')).toBeVisible();
			await rec.shot(page, 'inbox-open');
			await rec.check(page, 'Inbox, a row open');
		} else {
			// The rep works round it: the person's WhatsApp box and the messages in Activity.
			const badge = await mainNav(page).getByRole('link', { name: itemName('Inbox') }).getAttribute('aria-label').catch(() => '(none)');
			rec.note(`Inbox tab count while the page is broken: ${badge}`);
			await page.goto(`/sales/people/${second}?tab=whatsapp`);
			await hydrated(page);
		}
		await expect(waThread(page)).toContainText('pricing');
		await rec.shot(page, 'whatsapp-thread');
		await rec.check(page, broken ? 'Person page, WhatsApp box' : 'Inbox, thread');
	});

	await test.step('answer on WhatsApp', async () => {
		await page.getByTestId('wa-text').fill('Happy to. I will send the price sheet before our meeting.');
		await page.getByTestId('wa-text').press('Enter');
		await expect(waThread(page)).toContainText('price sheet');
		await rec.shot(page, 'whatsapp-answered');
		const inbox = (await (await page.request.get('/api/sales/inbox')).json()) as { items: { name: string; channels: { channel: string }[] }[] };
		rec.note(`inbox after the WhatsApp answer: ${JSON.stringify(inbox.items.map((i) => [i.name, i.channels.map((c) => c.channel)]))}`);
	});

	await test.step('the target counter moved', async () => {
		await goTo(page, 'Today');
		await expect(page.getByTestId('today-progress')).toHaveText('2 of 50 calls');
		await rec.shot(page, 'today-after');
	});
});

// ---------------------------------------------------------------------------------------------
// J2 The lead's morning
// ---------------------------------------------------------------------------------------------
journey('J2', "the lead's morning", async ({ page, request, rec, browser, f }) => {
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const parkedPerson = mine[7];
	await test.step('setup: rep A has 6 late follow-ups and one lead whose tries ran out', async () => {
		const rep = await (await browser.newContext({ baseURL: WEB })).newPage();
		await signInAs(rep, f.rep_a.email);
		for (const p of mine.slice(0, 6)) {
			const res = await rep.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: dayIn('Asia/Kolkata', -5) } });
			expect(res.ok(), await res.text()).toBeTruthy();
		}
		// As many unanswered calls as the retry rule allows (five by default) park the lead. The first
		// time her tries run out she moves by herself to another rep (15 Dec: people move one by
		// one); when Rina's run out too she stays parked.
		const before = (await (await rep.request.get(`/api/sales/people/${parkedPerson.id}`)).json()) as { tries_max: number };
		const runOut = async (who: typeof rep) => {
			for (let i = 0; i < before.tries_max; i++) {
				const res = await who.request.post(`/api/sales/people/${parkedPerson.id}/wrap-up`, { data: { source: 'phone', connected: false, remark: `attempt ${i + 1}` } });
				expect(res.status(), await res.text()).toBe(200);
			}
		};
		await runOut(rep);
		await signInAs(rep, f.lead.email);
		await expect
			.poll(async () => ((await (await rep.request.get(`/api/sales/people/${parkedPerson.id}`)).json()) as { owner_id: string | null }).owner_id, { timeout: 30_000 })
			.toBe(f.rep_b.id);
		await signInAs(rep, f.rep_b.email);
		await runOut(rep);
		await rep.context().close();
	});

	await test.step('Team board', async () => {
		await signInAs(page, f.lead.email);
		await page.goto('/');
		await hydrated(page);
		rec.note(`the lead lands on ${page.url().replace(WEB, '')}`);
		await page.goto('/sales/team');
		await hydrated(page);
		const row = page.getByTestId('board-row').filter({ hasText: 'Ravi Rep' });
		await expect.soft(row.getByTestId('board-check')).toHaveText(/[Bb]ehind on next actions/);
		await expect.soft(page.getByTestId('board-alerts')).toBeVisible();
		rec.note(`board alerts: ${(await page.getByTestId('board-alerts').innerText().catch(() => '(none)')).replace(/\s+/g, ' ')}`);
		await rec.shot(page, 'team-board');
		await rec.check(page, 'Team board');
	});

	await test.step("a flagged rep: their day read-only", async () => {
		await page.getByRole('link', { name: 'Ravi Rep' }).click();
		await expect(page).toHaveURL(new RegExp(`/sales/today\\?rep=${f.rep_a.id}$`));
		await hydrated(page);
		await expect(page.getByTestId('today-viewing')).toContainText("You are viewing Ravi's day");
		await expect.soft(page.getByTestId('start-calling')).toHaveCount(0);
		await expect.soft(page.getByTestId('today-list')).toContainText(mine[0].name);
		await rec.shot(page, 'rep-day-readonly');
		await rec.check(page, "Today, the lead viewing a rep's day");
	});

	await test.step('Parked: bring back', async () => {
		await goTo(page, 'Parked');
		await expect(page.getByTestId('parked-row')).toHaveCount(1);
		await expect(page.getByTestId('parked-row')).toContainText(parkedPerson.name);
		await rec.shot(page, 'parked');
		await rec.check(page, 'Parked');
		await page.getByTestId('parked-all').check();
		await page.getByTestId('parked-bring-back').click();
		await expect(page.getByTestId('parked-empty')).toBeVisible();
		await rec.shot(page, 'parked-brought-back');
	});

	let importUrl = '';
	await test.step('Imports: the spreadsheet', async () => {
		await goTo(page, 'Imports');
		await rec.shot(page, 'imports');
		await rec.check(page, 'Imports');
		await page.getByTestId('import-open').click();
		await page.getByTestId('import-file').setInputFiles(SHEET);
		await page.getByTestId('import-check').click();
		await expect(page.getByTestId('import-check-step')).toBeVisible();
		await expect.soft(page.getByTestId('preview-counts')).toContainText('25 new, 1 already here, 3 skipped (no mobile), 1 to review');
		await rec.shot(page, 'import-check');
		await rec.check(page, 'Imports, check step');
		await page.getByTestId('import-list-name').fill('Autumn sheet');
		await page.getByLabel('India', { exact: true }).check();
		await page.getByTestId('import-start').click();
		await expect(page).toHaveURL(/\/sales\/imports\/[0-9a-f-]{36}$/);
		await expect(page.getByTestId('import-progress')).toHaveAttribute('data-state', 'done', { timeout: 60_000 });
		importUrl = page.url();
		await rec.shot(page, 'import-done');
		await rec.check(page, 'Import progress (done)');
	});

	await test.step('the review queue', async () => {
		const queue = page.getByTestId('review-queue');
		// The seed's Anita Rao at Brightleaf waits too (same name at the same company, 18 Dec).
		await expect(queue).toContainText('1 row needs a decision');
		await rec.shot(page, 'review-queue');
		await page.getByTestId('review-skip').click();
		await expect(queue).toHaveCount(0);
		await rec.shot(page, 'review-done');
	});

	await test.step('list priority', async () => {
		await page.goto('/sales/imports');
		await hydrated(page);
		const rows = page.getByTestId('list-row');
		const names = await rows.locator('.name').allInnerTexts();
		rec.note(`lists before: ${names.join(' > ')}`);
		const autumn = rows.filter({ hasText: 'Autumn sheet' });
		await expect(autumn).toHaveCount(1);
		// UX 9.9: each list has its own up and down arrows. A new list is on top (27 Dec 2026).
		await autumn.getByRole('button', { name: 'Move Autumn sheet down' }).click();
		await expect(page.getByRole('status').filter({ hasText: 'moved down' })).toBeAttached();
		rec.note(`lists after: ${(await rows.locator('.name').allInnerTexts()).join(' > ')}`);
		await rec.shot(page, 'list-priority');
	});

	await test.step('Numbers by import list and the CSV', async () => {
		await goTo(page, 'Numbers');
		await rec.shot(page, 'numbers');
		await rec.check(page, 'Numbers');
		await page.getByTestId('numbers-view-calls').click();
		await pickOption(page.getByTestId('numbers-cut'), 'By import list');
		await expect(page).toHaveURL(/by=list/);
		await hydrated(page);
		rec.note(`numbers rows by list: ${(await page.getByTestId('numbers-row').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ')).join(' | ')}`);
		await rec.shot(page, 'numbers-by-list');
		await rec.check(page, 'Numbers, by import list');
		const href = await page.getByTestId('numbers-csv').getAttribute('href');
		expect(href).toMatch(/by=list/);
		const csv = await page.request.get(href!);
		expect.soft(csv.status()).toBe(200);
		rec.note(`CSV content-type: ${csv.headers()['content-type']}; disposition: ${csv.headers()['content-disposition']}`);
		const text = await csv.text();
		writeFileSync(`${OUT}/J2-${rec.size}-numbers.csv`, text);
		rec.note(`CSV first lines: ${text.split('\n').slice(0, 4).join(' / ')}`);
	});
	rec.note(`import page: ${importUrl.replace(WEB, '')}`);
});

// ---------------------------------------------------------------------------------------------
// J3 Leave and cover
// ---------------------------------------------------------------------------------------------
journey('J3', 'leave and cover', async ({ page, rec, browser, f }) => {
	const mine = f.people.filter((p) => p.owner_id === f.rep_a.id);
	const due = mine.slice(0, 2);
	const today = dayIn('Asia/Kolkata');
	await test.step('setup: rep A has two follow-ups due today', async () => {
		const rep = await (await browser.newContext({ baseURL: WEB })).newPage();
		await signInAs(rep, f.rep_a.email);
		for (const p of due) {
			const res = await rep.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: today } });
			expect(res.ok(), await res.text()).toBeTruthy();
		}
		await rep.context().close();
	});

	await test.step("rep B's Today before cover", async () => {
		await signInAs(page, f.rep_b.email);
		await page.goto('/sales/today');
		await hydrated(page);
		for (const p of due) await expect.soft(page.getByTestId('today-list')).not.toContainText(p.name);
		await rec.shot(page, 'repB-today-before');
	});

	await test.step('the lead sets rep A away with rep B covering', async () => {
		await signInAs(page, f.lead.email);
		await goTo(page, 'Statuses', { area: 'Settings' });
		await expect(page).toHaveURL(/\/settings\/sales\/statuses$/);
		await rec.shot(page, 'settings');
		await rec.check(page, 'Sales settings (lead)');
		// Cover for leave is on the Team page, in the row menu.
		await page.goto('/sales/team');
		await hydrated(page);
		const row = page.getByRole('button', { name: 'More for Ravi Rep' });
		await row.click();
		await page.getByRole('menuitem', { name: 'Cover for leave' }).click();
		const dialog = page.getByRole('dialog', { name: /Cover for Ravi/ });
		await expect(dialog).toBeVisible();
		await rec.shot(page, 'cover-dialog');
		await rec.check(page, 'Cover dialog');
		await pickOption(dialog.getByTestId('cover-by'), 'Rina Rep');
		await pickDate(dialog.getByTestId('cover-from'), today);
		await pickDate(dialog.getByTestId('cover-to'), dayIn('Asia/Kolkata', 2));
		await rec.shot(page, 'cover-filled');
		await dialog.getByTestId('cover-save').click();
		await expect(page.getByTestId('toast').getByText('Rina Rep covers Ravi Rep')).toBeVisible();
		await expect(page.getByTestId('cover-row')).toHaveCount(1);
		await rec.shot(page, 'cover-on');
	});

	await test.step("the covering rep's Today shows the due people", async () => {
		await signInAs(page, f.rep_b.email);
		await page.goto('/sales/today');
		await hydrated(page);
		for (const p of due) await expect(page.getByTestId('today-list')).toContainText(p.name);
		await expect.soft(page.getByTestId('today-list')).toContainText('covering for');
		rec.note(`rep B due section: ${(await page.getByTestId('today-list').innerText()).replace(/\s+/g, ' ')}`);
		await rec.shot(page, 'repB-today-covering');
		await rec.check(page, 'Today (covering rep)');
		// The covering rep can open a covered person.
		await page.getByTestId('today-list').getByRole('link', { name: due[0].name, exact: true }).click();
		await expect(page.getByRole('heading', { name: due[0].name, level: 1 })).toBeVisible();
		await hydrated(page);
		await rec.shot(page, 'repB-covered-person');
		await rec.check(page, 'Person page (covering rep)');
	});

	await test.step('rep A (away) sees their day', async () => {
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/today');
		await hydrated(page);
		rec.note(`rep A Today while away: ${(await page.locator('main').innerText()).replace(/\s+/g, ' ').slice(0, 300)}`);
		await rec.shot(page, 'repA-today-away');
	});

	await test.step('cover ends', async () => {
		await signInAs(page, f.lead.email);
		await page.goto('/sales/team');
		await hydrated(page);
		await page.getByTestId('cover-row').getByRole('button', { name: 'End cover' }).click();
		// It asks first (UX round 2, no. 13).
		await page.getByRole('dialog').getByRole('button', { name: 'End cover' }).click();
		await expect(page.getByTestId('toast').getByText('Cover for Ravi Rep ended')).toBeVisible();
		await expect(page.getByTestId('cover-row')).toHaveCount(0);
		await rec.shot(page, 'cover-ended');
		await signInAs(page, f.rep_b.email);
		await page.goto('/sales/today');
		await hydrated(page);
		for (const p of due) await expect(page.getByTestId('today-list')).not.toContainText(p.name);
		await rec.shot(page, 'repB-today-after');
		const back = await page.request.get(`/api/sales/people/${due[0].id}`);
		rec.note(`rep B opening a formerly covered person after the end: HTTP ${back.status()}`);
		expect.soft(back.status()).toBe(404);
	});
});

// ---------------------------------------------------------------------------------------------
// J4 Won
// ---------------------------------------------------------------------------------------------
journey('J4', 'won: MS, DC, onboard, the Admin sees it', async ({ page, rec, browser, seed, f }) => {
	// A company has no owner since 15 Dec: take a company where rep A has a person.
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	const company = f.companies.find((c) => c.id === person.company_id)!;
	await test.step('MS: a meeting set on the person page', async () => {
		await signInAs(page, f.rep_a.email);
		await page.goto(`/sales/people/${person.id}`);
		await hydrated(page);
		// There is one place to set a status: the outcome form, opened by hand.
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await form.getByTestId('status-MS').click();
		await expect(form.getByTestId('status-detail')).toBeVisible();
		// The fixture lead has no email: Meeting scheduled needs one (23 Dec).
		await form.getByTestId('outcome-email-input').fill('client@example.test');
		await pickDate(form.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), dayIn('Asia/Kolkata', 3));
		await pickOption(form.getByTestId('meeting-time'), '15:00');
		await rec.shot(page, 'ms-detail');
		await rec.check(page, 'Person page, MS detail open');
		await form.getByTestId('wrapup-save').click();
		await expect(form).toHaveCount(0);
		await page.goto(`/sales/people/${person.id}`);
		await hydrated(page);
		await expect(page.getByTestId('timeline').locator('li').filter({ hasText: 'Answered' }).first()).toContainText('Meeting scheduled');
		await rec.shot(page, 'ms-saved');
	});

	await test.step('DC', async () => {
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await form.getByTestId('status-DC').click();
		if (await form.getByTestId('status-detail').isVisible().catch(() => false)) {
			rec.note('DC asked for details before saving');
			await rec.shot(page, 'dc-detail');
		}
		await form.getByTestId('wrapup-save').click();
		await expect(form).toHaveCount(0);
		await page.goto(`/sales/people/${person.id}`);
		await hydrated(page);
		await expect(page.getByTestId('timeline').getByText(/Meeting scheduled → /)).toBeVisible();
		await rec.shot(page, 'dc-saved');
	});

	let projectId = '';
	await test.step('Onboard from the company page', async () => {
		await page.goto(`/companies/${company.id}`);
		await hydrated(page);
		await rec.shot(page, 'company');
		await rec.check(page, 'Company page');
		await page.getByTestId('onboard-button').click();
		const dialog = page.getByRole('dialog', { name: `Mark ${company.name} onboarded` });
		await expect(dialog).toBeVisible();
		await rec.shot(page, 'onboard-dialog');
		await rec.check(page, 'Onboard dialog');
		await dialog.getByLabel('Project name').fill('Launch film');
		await dialog.getByRole('button', { name: 'Mark onboarded' }).click();
		// The company is a client now, on the same address.
		await expect(page).toHaveURL(new RegExp(`/companies/${company.id}$`));
		await expect(page.getByTestId('company-stage')).toContainText('Client since');
		await expect(page.getByTestId('onboarded')).toContainText('Onboarded');
		await rec.shot(page, 'onboarded');
		const check = (await (await page.request.get(`/api/sales/onboard/${company.id}/check`)).json()) as { project_id?: string };
		projectId = check.project_id ?? '';
		rec.note(`project id: ${projectId}`);
		const after = (await (await page.request.get(`/api/sales/people/${person.id}`)).json()) as { status: string };
		rec.note(`contact status after onboarding: ${after.status}`);
		expect.soft(after.status).toBe('CO');
	});

	await test.step('an Admin sees the notice and the draft project', async () => {
		const ctx = await browser.newContext({ baseURL: WEB, viewport: page.viewportSize()! });
		const admin = await ctx.newPage();
		await signInAs(admin, seed.admin_email);
		await admin.goto('/notifications');
		await hydrated(admin);
		const notice = admin.getByText(`Sales onboarded ${company.name}. Set up the project.`);
		await expect(notice).toBeVisible();
		await rec.shot(admin, 'admin-notice');
		await notice.first().click();
		await admin.waitForLoadState('networkidle').catch(() => {});
		rec.note(`clicking the notice goes to ${admin.url().replace(WEB, '')}`);
		if (!/\/projects\//.test(admin.url()) && projectId) await admin.goto(`/projects/${projectId}`);
		await hydrated(admin);
		await expect(admin.getByText('Launch film').first()).toBeVisible();
		rec.note(`project page text: ${(await admin.locator('main').innerText()).replace(/\s+/g, ' ').slice(0, 400)}`);
		await rec.shot(admin, 'admin-draft-project');
		// The Admin on the sales company page: the link to the project.
		const res = await admin.goto(`/companies/${company.id}`);
		rec.note(`Admin opening the sales company page: HTTP ${res?.status()}`);
		if (res?.status() === 200) {
			await hydrated(admin);
			await expect.soft(admin.getByRole('link', { name: 'Open project' })).toBeVisible();
			await rec.shot(admin, 'admin-company-link');
		}
		await ctx.close();
	});
});

// ---------------------------------------------------------------------------------------------
// J5 Outsiders
// ---------------------------------------------------------------------------------------------
const SALES_PATHS = (f: SalesFixture) => [
	'/sales',
	'/sales/today',
	'/sales/inbox',
	'/sales/people',
	`/sales/people/${f.people[0].id}`,
	`/sales/companies/${f.companies[0].id}`,
	'/sales/team',
	'/sales/numbers',
	'/sales/imports',
	'/sales/parked',
	'/settings/sales'
];

journey('J5', 'outsiders', async ({ page, rec, seed, f }) => {
	for (const [who, email] of [
		['artist', seed.artist_email],
		['client', seed.client_email]
	] as const) {
		await test.step(`a studio ${who} tries /sales/*`, async () => {
			await signInAs(page, email);
			for (const path of SALES_PATHS(f)) {
				const res = await page.goto(path);
				const status = res?.status();
				const h = await page.getByRole('heading', { level: 1 }).first().innerText().catch(() => '(no h1)');
				const body = (await page.locator('body').innerText()).toLowerCase();
				const leaks = f.people.filter((p) => body.includes(p.name.toLowerCase())).map((p) => p.name);
				rec.note(`${who} ${path}: HTTP ${status}, h1 "${h}"${leaks.length ? `, LEAKS ${leaks.join(', ')}` : ''}`);
				expect.soft(status, `${who} ${path}`).toBe(404);
				await expect.soft(page.getByRole('heading', { name: 'Not found' }), `${who} ${path}`).toBeVisible();
				expect.soft(leaks, `${who} ${path}`).toEqual([]);
				if (path === '/sales/today' || path.startsWith('/sales/people/')) {
					await rec.shot(page, `${who}${path.replace(/\//g, '-').replace(/-[0-9a-f-]{36}$/, '-id')}`);
				}
			}
			// The API answers the same.
			for (const api of ['/api/sales/today', '/api/sales/people', `/api/sales/people/${f.people[0].id}`, '/api/sales/inbox']) {
				const r = await page.request.get(api);
				rec.note(`${who} GET ${api}: HTTP ${r.status()}`);
				expect.soft([403, 404], `${who} ${api}`).toContain(r.status());
			}
			await page.goto('/');
			await hydrated(page);
			await expect.soft(page.getByRole('link', { name: 'Sales' })).toHaveCount(0);
			await rec.shot(page, `${who}-home`);
		});
	}

	await test.step('a signed-out visitor tries /sales/*', async () => {
		await page.context().clearCookies();
		for (const path of SALES_PATHS(f)) {
			await page.goto(path);
			const url = page.url().replace(WEB, '');
			rec.note(`signed-out ${path}: lands on ${url}`);
			expect.soft(url, path).toMatch(/^\/sign-in/);
		}
		await page.goto('/sales/today');
		await hydrated(page);
		await rec.shot(page, 'signed-out-today');
		await rec.check(page, 'Sign-in page (from /sales/today)');
		for (const api of ['/api/sales/today', '/api/sales/people']) {
			const r = await page.request.get(api);
			rec.note(`signed-out GET ${api}: HTTP ${r.status()}`);
			expect.soft([401, 403, 404], api).toContain(r.status());
		}
	});
});

// ---------------------------------------------------------------------------------------------
// Probe: Exotel rings the rep's own leg before the server's "call started" answer reaches the tab.
// ---------------------------------------------------------------------------------------------
test('J1x probe: own leg rings before the start answer arrives (desktop)', async ({ page, request, context }) => {
	await context.route(/^https:\/\/([a-z0-9-]+\.)*(google|googleapis|exotel|facebook)\.com\//, (r) => r.abort());
	const rec = new Recorder('J1x', 'desktop');
	await page.setViewportSize(SIZES.desktop);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	await fakeCalls(request, { action: 'enable', user_id: f.rep_a.id });
	await fakeSoftphone(page);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	// The start answer is held back 1.5 s, as on a slow line; the leg rings meanwhile.
	await page.route('**/api/sales/calls', async (route) => {
		if (route.request().method() === 'POST') await new Promise((r) => setTimeout(r, 1500));
		await route.continue();
	});
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('phone-dock')).toContainText('Phone ready');
	try {
		await startCall(page);
		const card = page.getByTestId('call-card');
		await expect(card).toBeVisible();
		rec.note(`phase when the leg rings: ${await card.getAttribute('data-phase')}`);
		await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
		await expect(card).toContainText('On call');
		await page.waitForTimeout(2500);
		const calls = (await (await page.request.get(`/api/sales/people/${p.id}/calls`)).json()) as { calls: { id: string }[] };
		rec.note(`calls on the server: ${calls.calls.length}`);
		if (calls.calls[0]) await fakeCalls(request, { action: 'details', call_id: calls.calls[0].id, status: 'no-answer', talk_s: 0, duration_s: 20 });
		await page.getByTestId('call-hang-up').click();
		const shown = await page.getByTestId('outcome-form').waitFor({ state: 'visible', timeout: 20_000 }).then(() => true, () => false);
		rec.note(`wrap-up card after hang-up: ${shown ? 'shown' : 'NOT shown within 20 s'}`);
		await rec.shot(page, 'after-hang-up');
		await page.reload();
		await hydrated(page);
		const back = await page.getByTestId('outcome-form').waitFor({ state: 'visible', timeout: 10_000 }).then(() => true, () => false);
		rec.note(`after a reload: wrap-up ${back ? 'shown' : 'not shown'}`);
		await rec.shot(page, 'after-reload');
		rec.write('probe');
	} catch (e) {
		rec.write('fail', String(e));
		throw e;
	}
});

// ---------------------------------------------------------------------------------------------
// Probe: does the Inbox page load (empty; one WhatsApp row; WhatsApp and email on one row)?
// ---------------------------------------------------------------------------------------------
test('J1y probe: the Inbox page loads (desktop)', async ({ page, request, context }) => {
	await context.route(/^https:\/\/([a-z0-9-]+\.)*(google|googleapis|exotel|facebook)\.com\//, (r) => r.abort());
	const rec = new Recorder('J1y', 'desktop');
	page.on('console', (m) => {
		if (m.type() === 'error') rec.note(`console error: ${m.text().slice(0, 160)}`);
	});
	await page.setViewportSize(SIZES.desktop);
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	const f = await salesFixture(request);
	const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const visit = async (label: string) => {
		await page.goto('/sales/inbox');
		await hydrated(page);
		await page.waitForTimeout(1500);
		const broken = await page.getByRole('heading', { name: 'Something went wrong' }).isVisible();
		rec.note(`${label}: ${broken ? 'ERROR PAGE' : 'loads'}; rows ${await page.getByTestId('inbox-row').count()}`);
		await rec.shot(page, label);
	};
	await visit('empty');
	await whatsappIn(request, p.phone, 'Hello there');
	await visit('one-whatsapp-row');
	await page.getByTestId('inbox-row').first().click().catch(() => {});
	await page.waitForTimeout(1500);
	rec.note(`open row: ${(await page.getByRole('heading', { name: 'Something went wrong' }).isVisible()) ? 'ERROR PAGE' : 'loads'}`);
	await rec.shot(page, 'row-open');
	rec.write('probe');
});
