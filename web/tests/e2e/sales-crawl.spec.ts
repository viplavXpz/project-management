/**
 * The sales crawl: every screen of the sales side, for each person who works there, and on it
 * every control a person can press, however small (owner, 22 Dec 2026: "goes through each screen
 * and each button that can be pressed, no matter how small and unlikely, and see if all works
 * and nothing breaks").
 *
 * Slow: it runs only with `SALES_CRAWL=1`. One test per (person, screen), titled
 * `{person} · {screen}`, so `-g "SDR ·"` crawls one person and `-g "lead-meeting"` one screen.
 * `SALES_CRAWL_INNER` (default 10) caps how many controls inside one dialog, menu or list are
 * pressed; `SALES_CRAWL_ROWS` (default 3) how many rows of one table or list.
 *
 * How a screen is crawled:
 * 1. The screen is opened and every control in its main region is listed by role: button, link,
 *    menu item, tab, checkbox, switch, combobox, radio. Rows of a table or list are sampled (the
 *    first `SALES_CRAWL_ROWS`): row 40 has the same controls as row 2.
 * 2. Each control is pressed from a fresh load of the screen, so presses never chain:
 *    - a dialog, menu, list box, popover or the outcome form that opens is checked (drawn, not
 *      empty), closed with Escape (or its Cancel / Close), and the focus must not fall to
 *      <body>; the controls inside it are then pressed one level deep, each from a fresh load and
 *      a fresh opening (a dialog opened by a menu item counts as the first level). A dialog with
 *      text fields is also sent empty and with plainly wrong values (422, 409 and 400 are then
 *      expected answers);
 *    - a link that goes to another page: the page must draw, then Back must too.
 * 3. A form of the screen itself (a settings form, the note box) is sent empty and wrong too.
 * 4. The lead page and Today: the keys Alt+C, Alt+O, Alt+H, 1 to 6 in the outcome form, Escape,
 *    and Ctrl+Enter in the note box.
 *
 * A finding (the test fails once, at its end, with every finding listed by person, screen and
 * control): an uncaught page error; a console error; a 5xx; a 4xx other than an expected answer
 * to a deliberately wrong form; the error page; an empty main region; a control that cannot be
 * pressed; a dialog that cannot be closed; the focus lost to <body> after closing one.
 *
 * Not pressed, and why (listed in each test's report, `crawl-report` attachment):
 * - what leaves the sales area (another part of the portal, Sign out) or the portal (Google
 *   Meet, LinkedIn, a company's website, mail): another spec's area, or a real site;
 * - Connect Google: the real consent page (the flow specs connect through the fake);
 * - the action of a confirm (Delete, Move them and delete, Cancel meeting…) and the main button
 *   of a dialog without text fields (Move, Book, Start cover, Move their leads…): only the first
 *   dialog is opened; the flow specs do these actions with known data;
 * - the app's shell around the main region (sidebar, top bar, toasts, the phone dock): shell.spec,
 *   floating.spec and sales-calling.spec cover it.
 * `tel:` links are pressed: the click is stopped before any dialler (`noDialler`).
 *
 * The world: `crawlWorld` (sales-crawl-world.ts), built afresh for each test.
 *
 * From web/:  SALES_CRAWL=1 npx playwright test sales-crawl -g "SDR · today"
 */
import { expect, test, type ConsoleMessage, type Locator, type Page, type Request, type Response } from '@playwright/test';
import {
	catchCopies,
	crawlWorld,
	hydrated,
	noDialler,
	noTopUp,
	type CrawlWorld,
	type Need
} from './sales-crawl-world';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';

test.skip(!process.env.SALES_CRAWL, 'the sales crawl is slow: run it with SALES_CRAWL=1');
test.use({ baseURL: WEB, actionTimeout: 8_000, navigationTimeout: 30_000 });
// One (person, screen): the world (up to a minute) and a few hundred fresh loads.
test.describe.configure({ timeout: 40 * 60_000 });

const INNER = Number(process.env.SALES_CRAWL_INNER ?? 10);
const ROWS = Number(process.env.SALES_CRAWL_ROWS ?? 3);

// ---------------------------------------------------------------------------------------------
// Who crawls, and what
// ---------------------------------------------------------------------------------------------

type RoleKey = 'sdr' | 'manager' | 'admin';
const ROLES: { key: RoleKey; title: string }[] = [
	{ key: 'sdr', title: 'SDR' },
	{ key: 'manager', title: 'Sales manager' },
	{ key: 'admin', title: 'Admin who takes leads' }
];
const ALL: RoleKey[] = ['sdr', 'manager', 'admin'];
const TEAM: RoleKey[] = ['manager', 'admin'];

interface Screen {
	key: string;
	about: string;
	who: RoleKey[];
	path: (w: CrawlWorld) => string | null;
	needs?: Need[];
	viewport?: { width: number; height: number };
	/** Which keys to try on it. */
	keys?: 'lead' | 'today';
}

const PHONE = { width: 390, height: 844 };
const lead = (pick: (w: CrawlWorld) => string | null) => (w: CrawlWorld) => {
	const id = pick(w);
	return id ? `/sales/people/${id}` : null;
};

export const SCREENS: Screen[] = [
	{ key: 'today', about: 'Today, the table', who: ALL, path: () => '/sales/today', keys: 'today' },
	{ key: 'today-phone', about: 'Today at phone width (the two-line list)', who: ['sdr'], path: () => '/sales/today', viewport: PHONE },
	{ key: 'lead-fresh', about: 'a fresh lead', who: ALL, path: lead((w) => w.leads.fresh), keys: 'lead' },
	{ key: 'lead-queue', about: 'a lead opened from Today (the queue bar)', who: ['sdr'], path: (w) => `/sales/people/${w.leads.fresh}?queue=today` },
	{ key: 'lead-fresh-phone', about: 'a fresh lead at phone width (tabs, the lead bar)', who: ['sdr'], path: lead((w) => w.leads.fresh), viewport: PHONE },
	{ key: 'lead-history', about: 'a lead with notes, a call, a status and a WhatsApp', who: ALL, path: lead((w) => w.leads.history) },
	{ key: 'lead-meeting', about: 'a lead with a booked meeting', who: ALL, path: lead((w) => w.leads.meeting), needs: ['meeting'] },
	{ key: 'lead-closed', about: 'a closed lead (Not interested)', who: ALL, path: lead((w) => w.leads.closed) },
	{ key: 'lead-dnc', about: 'a do-not-contact lead', who: ALL, path: lead((w) => w.leads.dnc) },
	{ key: 'lead-no-number', about: 'a lead with no number', who: ALL, path: lead((w) => w.leads.noNumber) },
	{ key: 'lead-own', about: "one of the Admin's own leads", who: ['admin'], path: lead((w) => w.leads.adminsOwn) },
	{ key: 'booked', about: 'Booked by me: a DC lead, read only', who: ['sdr'], path: (w) => `/sales/booked/${w.leads.booked}`, needs: ['booked'] },
	{ key: 'leads', about: 'Leads: the table, filters, column menus, bulk select', who: ALL, path: () => '/sales/people' },
	{ key: 'leads-booked', about: 'Leads: Booked by me', who: ['sdr'], path: () => '/sales/people?booked_by_me=true', needs: ['booked'] },
	{ key: 'companies', about: 'Companies', who: ALL, path: () => '/sales/companies' },
	{ key: 'company', about: 'a company page (Brightleaf Appliances)', who: ALL, path: (w) => `/companies/${w.company}` },
	{ key: 'inbox', about: 'Inbox', who: ALL, path: () => '/sales/inbox' },
	{ key: 'team', about: 'Team board', who: TEAM, path: () => '/sales/team' },
	{ key: 'numbers', about: 'Numbers (My numbers for an SDR): day and period, rep, Copy for WhatsApp', who: ALL, path: () => '/sales/numbers' },
	{ key: 'imports', about: 'Imports', who: TEAM, path: () => '/sales/imports' },
	{ key: 'import-review', about: 'an import with three rows to decide', who: TEAM, path: (w) => (w.reviewImport ? `/sales/imports/${w.reviewImport}` : null), needs: ['import'] },
	{ key: 'import-done', about: 'a finished import', who: TEAM, path: (w) => `/sales/imports/${w.doneImport}` },
	{ key: 'parked', about: 'Parked', who: TEAM, path: () => '/sales/parked' },
	{ key: 'settings-email', about: 'Settings: Email and calendar', who: ALL, path: () => '/settings/email' },
	...(
		[
			['statuses', 'Statuses'],
			['day', 'The day: tries, hours, follow-ups (Later today), the closer'],
			['team', 'Sales team and Change their day'],
			['calling', 'Calling'],
			['whatsapp', 'WhatsApp templates'],
			['email', 'Email templates (Add link)'],
			['reminders', 'Meeting reminders'],
			['board', 'Flags and warnings'],
			['reasons', 'Waiting for']
		] as const
	).map(([slug, about]): Screen => ({ key: `settings-sales-${slug}`, about: `Settings: ${about}`, who: TEAM, path: () => `/settings/sales/${slug}` }))
];

const emailOf = (w: CrawlWorld, r: RoleKey) => (r === 'sdr' ? w.who.sdr.email : r === 'manager' ? w.who.manager.email : w.who.admin.email);

// ---------------------------------------------------------------------------------------------
// The report
// ---------------------------------------------------------------------------------------------

class Report {
	findings: string[] = [];
	skipped: { control: string; why: string }[] = [];
	notes: string[] = [];
	counts = { listed: 0, pressed: 0, inner: 0, greyed: 0, sampledOut: 0, skipped: 0, gone: 0, unpressable: 0, forms: 0 };
	private seen = new Set<string>();
	constructor(readonly who: string, readonly screen: string) {}
	find(control: string, what: string) {
		const line = `${this.who} · ${this.screen} · ${control}: ${what}`;
		if (this.seen.has(line)) return;
		this.seen.add(line);
		this.findings.push(line);
	}
	skip(control: string, why: string) {
		this.counts.skipped++;
		this.skipped.push({ control, why });
	}
	note(text: string) {
		if (!this.notes.includes(text)) this.notes.push(text);
	}
}

// ---------------------------------------------------------------------------------------------
// Watching the page: errors, failed answers
// ---------------------------------------------------------------------------------------------

/** Answers that may be 4xx during a deliberately wrong submit. */
const FORM_REFUSALS = new Set([400, 409, 422]);

/**
 * Refusals that are the right answer, and that the page explains in words (checked against the
 * components when the first crawl found them): noted, not findings.
 */
const EXPECTED_REFUSALS: { method: string; path: RegExp; status: number; why: string }[] = [
	{
		method: 'POST',
		path: /^\/api\/sales\/apollo\/fetch\/preview$/,
		status: 409,
		why: 'Apollo is not set up on the test stack (no key): "Find number and email" says so in a toast (ApolloFetchButton)'
	},
	{
		method: 'PUT',
		path: /^\/api\/sales\/team\/[^/]+\/takes-leads$/,
		status: 422,
		why: 'someone who still has leads cannot stop taking them: the row says why, with "Move their leads…" (TeamSettings, takes-leads-refused)'
	}
];

class Watch {
	private problems: string[] = [];
	allowRefusals = false;
	constructor(page: Page, report: Report) {
		page.on('console', (m: ConsoleMessage) => {
			if (m.type() !== 'error') return;
			const text = m.text();
			// Every failed answer is logged by the browser too: the answer itself is judged below.
			if (/^Failed to load resource/.test(text)) return;
			// "Call from my phone" opens tel: (no dialler in a test browser).
			if (/Failed to launch 'tel:/.test(text)) return;
			this.problems.push(`console error: ${text.slice(0, 240)}`);
		});
		page.on('pageerror', (e: Error) => this.problems.push(`uncaught page error: ${e.message.slice(0, 240)}`));
		page.on('response', (r: Response) => {
			const s = r.status();
			if (s < 400) return;
			const url = new URL(r.url());
			const what = `${s} ${r.request().method()} ${url.pathname}${url.search}`;
			const known = EXPECTED_REFUSALS.find((e) => e.status === s && e.method === r.request().method() && e.path.test(url.pathname));
			if (known) {
				report.note(`expected refusal ${what}: ${known.why}`);
				return;
			}
			if (s >= 500) this.problems.push(`server error: ${what}`);
			else if (!(this.allowRefusals && FORM_REFUSALS.has(s))) this.problems.push(`refused: ${what}`);
		});
		page.on('requestfailed', (r: Request) => {
			const why = r.failure()?.errorText ?? 'failed';
			const url = new URL(r.url());
			if (why.includes('ERR_ABORTED')) return;
			if (!['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)) {
				report.note(`a request to another host was refused (localOnly): ${url.origin}${url.pathname}`);
				return;
			}
			if (url.protocol === 'tel:') return;
			this.problems.push(`request failed: ${why} ${r.method()} ${url.pathname}`);
		});
	}
	take(): string[] {
		const p = this.problems;
		this.problems = [];
		return p;
	}
}

// ---------------------------------------------------------------------------------------------
// In the page: listing controls, marking one, the open layers
// ---------------------------------------------------------------------------------------------

interface Target {
	role: string;
	name: string;
	/** role and name with numbers blurred: the same control after a count changes. */
	key: string;
	occ: number;
	greyed: 'disabled' | 'aria' | null;
	href: string | null;
	newTab: boolean;
	sampledOut: boolean;
	primary: boolean;
	closer: boolean;
	testid: string | null;
}

interface ScanArgs {
	scope: string;
	rows: number;
	stamp?: { key: string; occ: number } | null;
}

/** Runs in the page: list the controls under `scope` (or mark one with data-crawl-target). */
function scan(args: ScanArgs): { targets: Target[]; stamped: boolean } {
	const root = document.querySelector(args.scope);
	document.querySelectorAll('[data-crawl-target]').forEach((e) => e.removeAttribute('data-crawl-target'));
	if (!root) return { targets: [], stamped: false };
	const SEL =
		'a[href], button, summary, input[type="checkbox"], input[type="radio"], [role="button"], [role="link"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"], [role="tab"], [role="checkbox"], [role="switch"], [role="combobox"], [role="radio"], [role="option"]';
	const visible = (e: Element) => {
		const s = getComputedStyle(e);
		if (s.display === 'none' || s.visibility === 'hidden') return false;
		const r = e.getBoundingClientRect();
		if (r.width < 1 || r.height < 1) {
			// A native checkbox drawn by its label (opacity 0, tiny): its label is what is seen.
			return e instanceof HTMLInputElement && !!e.closest('label');
		}
		return !e.closest('[aria-hidden="true"], [inert]');
	};
	const roleOf = (e: Element) => {
		const r = e.getAttribute('role');
		if (r) return r;
		if (e instanceof HTMLAnchorElement) return 'link';
		if (e instanceof HTMLInputElement) return e.type === 'radio' ? 'radio' : 'checkbox';
		return 'button';
	};
	const clean = (t: string | null | undefined) => (t ?? '').replace(/\s+/g, ' ').trim();
	const nameOf = (e: Element) => {
		const label = e.getAttribute('aria-label');
		if (label) return clean(label);
		const by = e.getAttribute('aria-labelledby');
		if (by) {
			const t = by
				.split(/\s+/)
				.map((id) => document.getElementById(id)?.textContent ?? '')
				.join(' ');
			if (clean(t)) return clean(t);
		}
		if (e instanceof HTMLInputElement) {
			const l = (e.id && document.querySelector(`label[for="${CSS.escape(e.id)}"]`)) || e.closest('label');
			if (l) return clean(l.textContent);
		}
		return clean((e as HTMLElement).innerText) || clean(e.getAttribute('title')) || clean(e.getAttribute('placeholder')) || clean(e.getAttribute('data-testid'));
	};
	const all = Array.from(root.querySelectorAll(SEL)).filter((e) => visible(e) && !e.closest('[data-crawl-skip]'));
	// A control inside another control (an icon button inside a row link) is its own; a label's
	// checkbox and the label itself are one.
	const targets: Target[] = [];
	const occ = new Map<string, number>();
	let stamped = false;
	for (const e of all) {
		const role = roleOf(e);
		const name = nameOf(e).slice(0, 90);
		const key = `${role}|${name.replace(/\d+/g, '#')}`;
		const n = occ.get(key) ?? 0;
		occ.set(key, n + 1);
		let sampledOut = false;
		const row = e.closest('tr, [role="row"], li');
		if (row && root.contains(row) && row.parentElement) {
			const sibs = Array.from(row.parentElement.children).filter((c) => c.tagName === row.tagName);
			if (sibs.indexOf(row) >= args.rows) sampledOut = true;
		}
		const cls = (e as HTMLElement).classList;
		const isBtn = e instanceof HTMLButtonElement;
		const primary =
			(isBtn && (e as HTMLButtonElement).type === 'submit') ||
			(cls.contains('btn') && !cls.contains('quiet') && !cls.contains('text') && !cls.contains('icon') && !cls.contains('link'));
		// Greyed by the page: natively, or by aria-disabled / data-disabled (Bits UI's greyed menu
		// item) on it or around it, which Playwright also treats as not enabled.
		const greyed: Target['greyed'] = (e as HTMLButtonElement).disabled ? 'disabled' : e.closest('[aria-disabled="true"], [data-disabled]') ? 'aria' : null;
		const href = e instanceof HTMLAnchorElement ? e.getAttribute('href') : null;
		targets.push({
			role,
			name,
			key,
			occ: n,
			greyed,
			href,
			newTab: e instanceof HTMLAnchorElement && e.target === '_blank',
			sampledOut,
			primary,
			closer: /^(Cancel|Close|Done|Keep it|Keep the time|Not now|No|Change the time)$/i.test(name),
			testid: e.getAttribute('data-testid')
		});
		if (args.stamp && args.stamp.key === key && args.stamp.occ === n) {
			e.setAttribute('data-crawl-target', '1');
			stamped = true;
		}
	}
	return { targets, stamped };
}

const LAYER = '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], [data-testid="outcome-form"]';

/** Runs in the page: mark the layers open now as seen. */
function markSeen(sel: string) {
	document.querySelectorAll(sel).forEach((e) => {
		const s = getComputedStyle(e);
		const r = e.getBoundingClientRect();
		if (s.display !== 'none' && s.visibility !== 'hidden' && r.width > 0 && r.height > 0) e.setAttribute('data-crawl-seen', '1');
		else e.removeAttribute('data-crawl-seen');
	});
}

/** Runs in the page: the newest open layer not seen before, marked data-crawl-layer. */
function newLayer(sel: string): { kind: string; name: string; text: number; controls: number; textFields: number; confirm: boolean } | null {
	const shown = (e: Element) => {
		const s = getComputedStyle(e);
		const r = e.getBoundingClientRect();
		return s.display !== 'none' && s.visibility !== 'hidden' && r.width > 0 && r.height > 0;
	};
	const fresh = Array.from(document.querySelectorAll(sel)).filter((e) => !e.hasAttribute('data-crawl-seen') && shown(e));
	document.querySelectorAll('[data-crawl-layer]').forEach((e) => e.removeAttribute('data-crawl-layer'));
	const e = fresh[fresh.length - 1];
	if (!e) return null;
	e.setAttribute('data-crawl-layer', '1');
	const kind = e.getAttribute('data-testid') === 'outcome-form' ? 'outcome form' : (e.getAttribute('role') ?? 'layer');
	const by = e.getAttribute('aria-labelledby');
	const name = (e.getAttribute('aria-label') || (by ? document.getElementById(by)?.textContent : '') || '').replace(/\s+/g, ' ').trim();
	const textFields = e.querySelectorAll(
		'input:not([type]), input[type="text"], input[type="email"], input[type="url"], input[type="tel"], input[type="number"], input[type="search"], textarea, [contenteditable="true"]'
	).length;
	return {
		kind,
		name,
		text: ((e as HTMLElement).innerText ?? '').trim().length,
		controls: e.querySelectorAll('button, a[href], input, textarea, [role="option"], [role="menuitem"]').length,
		textFields,
		confirm: e.getAttribute('role') === 'alertdialog' || e.classList.contains('confirm') || !!e.querySelector('.confirm') || !!e.closest('.confirm')
	};
}

// ---------------------------------------------------------------------------------------------
// Pressing
// ---------------------------------------------------------------------------------------------

interface Ctx {
	page: Page;
	report: Report;
	watch: Watch;
	path: string;
	world: CrawlWorld;
}

/** One press of a chain: the control `key`/`occ` in `scope` (the main region, or the open layer). */
interface Step {
	scope: 'main' | 'layer' | 'form';
	key: string;
	occ: number;
	label: string;
	greyed?: Target['greyed'];
}

/**
 * Press a marked control as a person would: brought to the middle of its scroller first (a field
 * at a dialog's foot is otherwise under the dialog's own sticky buttons). A greyed one
 * (aria-disabled) is pressed too, by force: Playwright would wait for it to be enabled, and a
 * greyed control must do nothing and break nothing. A click that does not come back in time is
 * tried again in trial mode, to tell a control that cannot be pressed (covered, hidden) from a
 * click that was sent but whose wait never ended ("Call from my phone" opens tel:).
 */
async function press(el: Locator, greyed: Target['greyed'] = null): Promise<{ pressed: boolean; why?: string }> {
	await el.evaluate((e) => e.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })).catch(() => {});
	if (greyed === 'aria') {
		const ok = await el
			.click({ force: true, timeout: 5_000, noWaitAfter: true })
			.then(() => true)
			.catch(() => false);
		return ok ? { pressed: true } : { pressed: false, why: 'greyed, and not pressable even by force' };
	}
	const error = await el
		.click({ timeout: 5_000, noWaitAfter: true })
		.then(() => null)
		.catch((e: Error) => e.message);
	if (error === null) return { pressed: true };
	const trial = await el
		.click({ trial: true, timeout: 1_500 })
		.then(() => null)
		.catch((e: Error) => e.message);
	if (trial === null) return { pressed: true, why: 'the click was sent but its wait did not end in 5 s (tel: or a navigation that never commits)' };
	const why = /intercepts pointer events/.test(trial)
		? `covered: ${(/<[^>]+> intercepts pointer events/.exec(trial)?.[0] ?? 'another element').slice(0, 120)}`
		: /not visible|outside of the viewport/.test(trial)
			? 'not visible'
			: /not enabled|disabled/.test(trial)
				? 'greyed'
				: `not pressable: ${trial.split('\n')[0].slice(0, 120)}`;
	return { pressed: false, why };
}

const MAIN = 'main#main';
const SCOPES: Record<Step['scope'], string> = { main: MAIN, layer: '[data-crawl-layer]', form: '[data-crawl-form]' };

/** The requests each page has in flight, less the live stream (always open, so the browser's
 *  own "network idle" never comes). */
const inflight = new WeakMap<Page, Set<Request>>();
function trackRequests(page: Page) {
	const open = new Set<Request>();
	inflight.set(page, open);
	page.on('request', (r) => {
		if (r.resourceType() === 'eventsource' || r.resourceType() === 'websocket' || /\/api\/live\b/.test(r.url())) return;
		open.add(r);
	});
	page.on('requestfinished', (r) => open.delete(r));
	page.on('requestfailed', (r) => open.delete(r));
}

/** Wait until nothing has been in flight for 200 ms (3 s at most), then `ms` more. */
async function settle(page: Page, ms = 150) {
	const open = inflight.get(page);
	const end = Date.now() + 3_000;
	let quietSince = Date.now();
	while (Date.now() < end) {
		if (open && open.size > 0) quietSince = Date.now();
		else if (Date.now() - quietSince >= 200) break;
		await page.waitForTimeout(50);
	}
	await page.waitForTimeout(ms);
}

/** What is wrong with the page drawn now: the error page, an empty main region. */
async function pageProblems(page: Page): Promise<string[]> {
	return page
		.evaluate(() => {
			const out: string[] = [];
			const main = document.querySelector('main#main') ?? document.querySelector('main');
			const h1 = (document.querySelector('main h1, h1')?.textContent ?? '').trim();
			if (/^(Not found|Something went wrong|Back in a moment|You are offline)$/.test(h1)) out.push(`the error page ("${h1}")`);
			if (!main) out.push('no main region');
			else if (((main as HTMLElement).innerText ?? '').trim().length === 0 && !main.querySelector('img, svg, canvas, video')) out.push('the main region is empty');
			return out;
		})
		.catch((e) => [`could not read the page: ${String(e).slice(0, 120)}`]);
}

/** A call waiting for its outcome is never left behind: "Didn't call" logs nothing. */
async function clearPending(page: Page) {
	const didnt = page.getByTestId('didnt-call').first();
	if (await didnt.isVisible().catch(() => false)) {
		await didnt.click().catch(() => {});
		await settle(page, 150);
		return;
	}
	const waiting = page.getByTestId('open-outcome').or(page.getByTestId('outcome-waiting')).first();
	if (await waiting.isVisible().catch(() => false)) {
		await page.evaluate(() => {
			try {
				localStorage.clear();
				sessionStorage.clear();
			} catch {
				// Nothing to clear.
			}
		});
		await page.reload();
		await hydrated(page).catch(() => {});
	}
}

/** Open the screen afresh. */
async function fresh(c: Ctx) {
	await c.page.goto(c.path, { waitUntil: 'domcontentloaded' });
	await hydrated(c.page).catch(() => {});
	await settle(c.page, 200);
	await clearPending(c.page);
}

async function stamp(page: Page, step: Step): Promise<Locator | null> {
	const { stamped } = await page.evaluate(scan, { scope: SCOPES[step.scope], rows: 1e9, stamp: { key: step.key, occ: step.occ } });
	return stamped ? page.locator('[data-crawl-target]').first() : null;
}

async function list(page: Page, scope: Step['scope'], rows: number): Promise<Target[]> {
	return (await page.evaluate(scan, { scope: SCOPES[scope], rows, stamp: null })).targets;
}

/**
 * Reopen a chain from a fresh load: press each step in turn. Answers the last layer opened (or
 * null when the last press opened none), or 'gone' when a step's control is no longer there.
 */
async function replay(c: Ctx, chain: Step[]): Promise<'gone' | 'stuck' | ReturnType<typeof newLayer>> {
	await fresh(c);
	let layer: ReturnType<typeof newLayer> = null;
	for (const s of chain) {
		const el = await stamp(c.page, s);
		if (!el) return 'gone';
		await c.page.evaluate(markSeen, LAYER);
		const { pressed } = await press(el, s.greyed ?? null);
		if (!pressed) return 'stuck';
		await settle(c.page, 200);
		layer = await c.page.evaluate(newLayer, LAYER);
	}
	return layer;
}

/** Close the open layer as a person would; say what went wrong. */
async function closeLayer(c: Ctx, label: string, kind: string) {
	const page = c.page;
	const layer = page.locator('[data-crawl-layer]').first();
	if (kind === 'outcome form') {
		const by = page.getByTestId('didnt-call').or(page.getByTestId('outcome-close')).first();
		if (await by.isVisible().catch(() => false)) await by.click().catch(() => {});
		else await page.keyboard.press('Escape');
	} else {
		await page.keyboard.press('Escape');
	}
	await page.waitForTimeout(300);
	// A dialog holding typed work asks before it is thrown away (unsaved.svelte.ts): say yes.
	const discard = async () => {
		const ask = page.getByRole('dialog', { name: 'Close without saving?' });
		if (await ask.isVisible().catch(() => false)) {
			await ask.getByRole('button', { name: 'Close without saving' }).click().catch(() => {});
			await page.waitForTimeout(300);
		}
	};
	await discard();
	if (await layer.isVisible().catch(() => false)) {
		const button = layer.getByRole('button', { name: /^(Cancel|Close|Done|Keep it|Keep the time|Not now|Change the time)$/ }).first();
		if (await button.isVisible().catch(() => false)) await button.click().catch(() => {});
		await page.waitForTimeout(300);
		await discard();
	}
	if (await layer.isVisible().catch(() => false)) {
		c.report.find(label, `the ${kind} could not be closed (Escape, then Cancel or Close, left it open)`);
		return;
	}
	const lost = await page.evaluate(() => !document.activeElement || document.activeElement === document.body);
	if (lost) c.report.find(label, `closing the ${kind} left the focus on <body>`);
}

/** Why a control is not pressed, or null. */
function skipWhy(t: Target, base: string, where: 'main' | 'layer', layerConfirm: boolean, layerHasFields: boolean): string | null {
	if (t.href) {
		if (/^mailto:/i.test(t.href)) return 'opens the mail app';
		if (/^https?:\/\//i.test(t.href) && !t.href.startsWith(WEB)) return 'leaves the portal (an outside site: Google Meet, LinkedIn, a website)';
		if (!/^tel:/i.test(t.href)) {
			const path = new URL(t.href, new URL(base, WEB)).pathname;
			if (/^\/api\/sales\/google\/connect/.test(path)) return 'Connect Google: the real consent page (the flow specs use the fake)';
			const inSales = /^\/(sales|companies)(\/|$)|^\/settings\/(sales|email)(\/|$)|^\/api\/sales\//.test(path);
			if (!inSales) return `leaves the sales area (${path})`;
		}
	}
	if (/^Sign out$/i.test(t.name)) return 'signs out';
	if (/Connect Google|Reconnect Google|Connect again|Connect another/i.test(t.name)) return 'Connect Google: the real consent page (the flow specs use the fake)';
	if (where === 'layer' && t.primary && !t.closer) {
		if (layerConfirm) return 'the action of a confirm: only its first dialog is opened (the flow specs do it)';
		if (layerHasFields) return 'sent empty and with wrong values instead (the form checks)';
		return 'the main button of a dialog without text fields: it commits (the flow specs do it)';
	}
	return null;
}

/** Press one control (the last step of `chain`) and judge what it did. */
async function pressOne(c: Ctx, chain: Step[], depth: number, parentKind: string | null) {
	const page = c.page;
	const label = chain.map((s) => s.label).join(' › ');
	const before = await replay(c, chain.slice(0, -1));
	if (before === 'gone' || before === 'stuck') {
		c.report.counts.gone++;
		c.report.note(`${label}: the way to it was no longer there after earlier presses`);
		return;
	}
	c.watch.take();
	const last = chain[chain.length - 1];
	const el = await stamp(page, last);
	if (!el) {
		c.report.counts.gone++;
		c.report.note(`${label}: no longer there after earlier presses`);
		return;
	}
	const fromPath = new URL(page.url()).pathname;
	await page.evaluate(markSeen, LAYER);
	const { pressed, why } = await press(el, last.greyed ?? null);
	if (!pressed) {
		c.report.counts.unpressable++;
		c.report.note(`${label}: not pressed (${why})`);
		return;
	}
	if (why) c.report.note(`${label}: ${why}`);
	if (last.greyed === 'aria') c.report.counts.greyed++;
	if (depth === 0) c.report.counts.pressed++;
	else c.report.counts.inner++;
	await page.waitForTimeout(150);
	await settle(page);
	const toPath = new URL(page.url()).pathname;

	if (toPath !== fromPath) {
		// It went to another page: that page draws, and Back draws this one again.
		await hydrated(page, 15_000).catch(() => c.report.find(label, `${toPath} never finished loading`));
		await settle(page);
		for (const p of await pageProblems(page)) c.report.find(label, `went to ${toPath}: ${p}`);
		for (const p of c.watch.take()) c.report.find(label, `went to ${toPath}: ${p}`);
		await clearPending(page);
		await page.goBack().catch(() => {});
		await hydrated(page, 15_000).catch(() => {});
		await settle(page);
		for (const p of await pageProblems(page)) c.report.find(label, `Back from ${toPath}: ${p}`);
		for (const p of c.watch.take()) c.report.find(label, `Back from ${toPath}: ${p}`);
		return;
	}

	const layer = await page.evaluate(newLayer, LAYER);
	if (layer) {
		const what = `${layer.kind}${layer.name ? ` "${layer.name}"` : ''}`;
		if (layer.text === 0 && layer.controls === 0) c.report.find(label, `opened an empty ${what}`);
		for (const p of c.watch.take()) c.report.find(label, `opening the ${what}: ${p}`);
		await closeLayer(c, label, layer.kind);
		for (const p of c.watch.take()) c.report.find(label, `closing the ${what}: ${p}`);
		// One level inside: the first layer, or a dialog a menu item opened.
		const walkInside = depth === 0 || (depth === 1 && parentKind === 'menu' && layer.kind !== 'menu');
		if (walkInside) await walkLayer(c, chain, layer, depth + 1);
		return;
	}
	for (const p of await pageProblems(page)) c.report.find(label, p);
	for (const p of c.watch.take()) c.report.find(label, p);
	await clearPending(page);
}

/** Press the controls inside an open layer, each from a fresh opening; send its form wrong. */
async function walkLayer(c: Ctx, chain: Step[], layer: NonNullable<ReturnType<typeof newLayer>>, depth: number) {
	const label = chain.map((s) => s.label).join(' › ');
	const opened = await replay(c, chain);
	if (!opened || opened === 'gone' || opened === 'stuck') return;
	const inside = await list(c.page, 'layer', ROWS);
	await closeLayer(c, label, opened.kind).catch(() => {});
	c.watch.take();
	const usable = inside.filter((t) => !t.sampledOut);
	let pick = usable;
	if (usable.length > INNER) {
		pick = [...usable.slice(0, INNER - 2), ...usable.slice(-2)];
		c.report.note(`${label}: ${usable.length} controls inside the ${layer.kind}; pressed ${pick.length} (the first ${INNER - 2} and the last 2)`);
	}
	for (const t of pick) {
		const name = `${t.role} "${t.name}"`;
		const why = skipWhy(t, c.path, 'layer', layer.confirm, layer.textFields > 0);
		if (why) {
			c.report.skip(`${label} › ${name}`, why);
			continue;
		}
		if (t.greyed === 'disabled') {
			c.report.counts.greyed++;
			continue;
		}
		if (t.closer && layer.kind !== 'menu') continue; // the close test pressed it already
		await pressOne(c, [...chain, { scope: 'layer', key: t.key, occ: t.occ, label: name, greyed: t.greyed }], depth, layer.kind);
	}
	if (layer.textFields > 0 && layer.kind !== 'listbox') {
		const primary = inside.find((t) => t.primary && !t.closer && !t.greyed);
		if (primary) await formChecks(c, chain, 'layer', { key: primary.key, occ: primary.occ, name: primary.name });
	}
}

/** Wrong values a person might type, by the field's type. */
function wrongFor(type: string): string {
	switch (type) {
		case 'email':
			return 'not-an-email';
		case 'url':
			return 'not a web address';
		case 'tel':
			return 'abc';
		case 'number':
			return '-99999';
		default:
			return '!!!';
	}
}

/**
 * Send a form empty, then with plainly wrong values: the page must answer with words, not break.
 * `scope` is the open layer (reopened by `chain`) or a form of the screen (`data-crawl-form`).
 */
async function formChecks(c: Ctx, chain: Step[], scope: 'layer' | 'form', submit: { key: string; occ: number; name: string }, formIndex = 0) {
	const page = c.page;
	const label = `${chain.map((s) => s.label).join(' › ') || 'the screen'}${scope === 'form' ? ` › form ${formIndex + 1}` : ''}`;
	for (const mode of ['empty', 'wrong'] as const) {
		if (scope === 'layer') {
			const opened = await replay(c, chain);
			if (!opened || opened === 'gone' || opened === 'stuck') return;
		} else {
			await fresh(c);
			const marked = await page.evaluate((i) => {
				document.querySelectorAll('[data-crawl-form]').forEach((e) => e.removeAttribute('data-crawl-form'));
				const f = document.querySelectorAll('main#main form')[i];
				f?.setAttribute('data-crawl-form', '1');
				return !!f;
			}, formIndex);
			if (!marked) return;
		}
		c.report.counts.forms++;
		const root = page.locator(SCOPES[scope]).first();
		const fields = root.locator(
			'input:not([type]):visible, input[type="text"]:visible, input[type="email"]:visible, input[type="url"]:visible, input[type="tel"]:visible, input[type="number"]:visible, input[type="search"]:visible, textarea:visible, [contenteditable="true"]:visible'
		);
		const n = await fields.count();
		for (let i = 0; i < n; i++) {
			const f = fields.nth(i);
			if (!(await f.isEditable().catch(() => false))) continue;
			const type = (await f.getAttribute('type')) ?? 'text';
			await f.fill(mode === 'empty' ? '' : wrongFor(type)).catch(() => {});
		}
		c.watch.take();
		c.watch.allowRefusals = true;
		const button = await stamp(page, { scope, key: submit.key, occ: submit.occ, label: submit.name });
		if (!button) {
			c.watch.allowRefusals = false;
			return;
		}
		const sent = await button
			.click({ timeout: 3_000 })
			.then(() => true)
			.catch(() => false);
		await settle(page, 400);
		c.watch.allowRefusals = false;
		const what = `sent ${mode === 'empty' ? 'empty' : 'with wrong values'} ("${submit.name}")`;
		if (!sent) c.report.note(`${label}: ${what}: the button stayed greyed`);
		for (const p of await pageProblems(page)) c.report.find(label, `${what}: ${p}`);
		for (const p of c.watch.take()) c.report.find(label, `${what}: ${p}`);
		if (scope === 'layer') {
			if (await page.locator('[data-crawl-layer]').isVisible().catch(() => false)) await closeLayer(c, `${label} (${what})`, 'dialog');
			else c.report.note(`${label}: ${what}: it was taken and the dialog closed`);
		}
		await clearPending(page);
	}
}

// ---------------------------------------------------------------------------------------------
// The keys
// ---------------------------------------------------------------------------------------------

async function keys(c: Ctx, which: 'lead' | 'today') {
	const page = c.page;
	const judge = async (label: string) => {
		await settle(page, 300);
		for (const p of await pageProblems(page)) c.report.find(label, p);
		for (const p of c.watch.take()) c.report.find(label, p);
	};
	const form = page.getByTestId('outcome-form');
	if (which === 'today') {
		for (const k of ['Alt+C', 'Alt+O', 'Alt+H', 'Escape']) {
			await fresh(c);
			c.watch.take();
			await page.keyboard.press(k);
			await judge(`key ${k} on Today`);
			await clearPending(page);
		}
		return;
	}
	// Alt+O: Log outcome; 1 to 6 choose; Escape is ignored once something is chosen.
	await fresh(c);
	c.watch.take();
	await page.keyboard.press('Alt+O');
	await settle(page, 300);
	if (!(await form.isVisible().catch(() => false))) c.report.find('key Alt+O', 'did not open the outcome form');
	else {
		for (const k of ['1', '2', '3', '4', '5', '6']) {
			await page.keyboard.press(k);
			await page.waitForTimeout(150);
		}
		const chosen = await form.locator('[data-status][aria-pressed="true"]').count();
		if (chosen !== 1) c.report.find('keys 1 to 6', `${chosen} statuses chosen after pressing 1 to 6 (one expected)`);
		await page.keyboard.press('Escape');
		await page.waitForTimeout(200);
		if (!(await form.isVisible().catch(() => false))) c.report.find('key Escape', 'closed the outcome form with a status chosen (it should be ignored)');
	}
	await judge('keys Alt+O, 1 to 6, Escape');
	// Alt+O then Escape at once: the empty form closes.
	await fresh(c);
	c.watch.take();
	await page.keyboard.press('Alt+O');
	await settle(page, 200);
	await page.keyboard.press('Escape');
	await page.waitForTimeout(250);
	if (await form.isVisible().catch(() => false)) c.report.find('key Escape', 'did not close an empty outcome form');
	await judge('keys Alt+O, Escape');
	// Alt+C: the call (from my phone here), then "Didn't call".
	await fresh(c);
	c.watch.take();
	await page.keyboard.press('Alt+C');
	await settle(page, 300);
	const callable = (await page.getByTestId('call-reason').count()) === 0;
	if (callable && !(await form.isVisible().catch(() => false))) c.report.find('key Alt+C', 'did not start the call (no outcome form)');
	await judge('key Alt+C');
	await clearPending(page);
	// Alt+H with no call: nothing happens, nothing breaks.
	await fresh(c);
	c.watch.take();
	await page.keyboard.press('Alt+H');
	await judge('key Alt+H (no call)');
	// Ctrl+Enter in the note box saves the note.
	await fresh(c);
	c.watch.take();
	const note = page.getByTestId('compose-note');
	if (await note.isVisible().catch(() => false)) {
		await note.click();
		const box = page.getByTestId('note-text');
		if (await box.isVisible().catch(() => false)) {
			const words = `Crawl note ${Date.now()}`;
			await box.fill(words);
			await box.press('Control+Enter');
			await settle(page, 400);
			if (!(await page.getByTestId('activity').getByText(words).isVisible().catch(() => false))) c.report.find('key Ctrl+Enter in the note box', 'the note did not appear in Activity');
		}
	}
	await judge('key Ctrl+Enter in the note box');
}

// ---------------------------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------------------------

for (const role of ROLES) {
	for (const screen of SCREENS.filter((s) => s.who.includes(role.key))) {
		test(`${role.title} · ${screen.key}`, async ({ page, context, request }, info) => {
			const report = new Report(role.title, screen.key);
			trackRequests(page);
			await localOnly(context);
			await noTopUp(page);
			await noDialler(page);
			await catchCopies(page);
			// A page that opens another tab (a Meet link, a download in a tab) is closed at once.
			context.on('page', (p) => {
				if (p !== page) {
					report.note(`opened a new tab: ${p.url() || '(blank)'}`);
					void p.close().catch(() => {});
				}
			});
			page.on('dialog', (d) => void (d.type() === 'beforeunload' ? d.accept() : d.dismiss()).catch(() => {}));
			page.on('download', (d) => report.note(`download: ${d.suggestedFilename()}`));
			if (screen.viewport) await page.setViewportSize(screen.viewport);

			const world = await crawlWorld(page, request, screen.needs ?? []);
			for (const p of world.problems) report.find('(setting up the world)', p);
			const path = screen.path(world);
			if (!path) {
				report.note('not applicable: the world has no such page');
				info.annotations.push({ type: 'not applicable', description: screen.about });
				return;
			}
			await signInAs(page, emailOf(world, role.key));
			const watch = new Watch(page, report);
			const c: Ctx = { page, report, watch, path, world };

			// The screen itself.
			await fresh(c);
			const landed = new URL(page.url()).pathname;
			if (landed !== new URL(path, WEB).pathname) report.find('(opening the screen)', `landed on ${landed} instead of ${path}`);
			for (const p of await pageProblems(page)) report.find('(opening the screen)', p);
			for (const p of watch.take()) report.find('(opening the screen)', p);

			// Every control of the main region.
			const targets = await list(page, 'main', ROWS);
			report.counts.listed = targets.length;
			for (const t of targets) {
				const name = `${t.role} "${t.name}"`;
				if (t.sampledOut) {
					report.counts.sampledOut++;
					continue;
				}
				const why = skipWhy(t, path, 'main', false, false);
				if (why) {
					report.skip(name, why);
					continue;
				}
				if (t.greyed === 'disabled') {
					report.counts.greyed++;
					continue;
				}
				await pressOne(c, [{ scope: 'main', key: t.key, occ: t.occ, label: name, greyed: t.greyed }], 0, null);
			}

			// The screen's own forms, sent empty and wrong.
			await fresh(c);
			const forms = await page.evaluate(() =>
				Array.from(document.querySelectorAll('main#main form')).map((f) => {
					const fields = f.querySelectorAll('input:not([type]), input[type="text"], input[type="email"], input[type="url"], input[type="tel"], input[type="number"], input[type="search"], textarea').length;
					const submit = f.querySelector('button[type="submit"], button:not([type])');
					return { fields, submit: !!submit };
				})
			);
			for (const [i, f] of forms.entries()) {
				if (!f.fields || !f.submit) continue;
				await page.evaluate((n) => {
					document.querySelectorAll('[data-crawl-form]').forEach((e) => e.removeAttribute('data-crawl-form'));
					document.querySelectorAll('main#main form')[n]?.setAttribute('data-crawl-form', '1');
				}, i);
				const inForm = await list(page, 'form', 1e9);
				const submit = inForm.find((t) => t.primary && !t.closer) ?? inForm.find((t) => /^(Save|Add|Send|Start|Check)/.test(t.name));
				if (submit) await formChecks(c, [], 'form', { key: submit.key, occ: submit.occ, name: submit.name }, i);
			}

			if (screen.keys) await keys(c, screen.keys);

			const line = `${role.title} · ${screen.key} (${path}): ${report.counts.listed} controls listed, ${report.counts.pressed} pressed, ${report.counts.inner} pressed inside dialogs and menus, ${report.counts.forms} form sends, ${report.counts.greyed} greyed, ${report.counts.sampledOut} rows sampled out, ${report.counts.skipped} skipped, ${report.counts.unpressable} not pressable, ${report.counts.gone} gone; ${report.findings.length} findings`;
			console.log(line);
			await info.attach('crawl-report', {
				contentType: 'application/json',
				body: JSON.stringify({ about: screen.about, path, ...report, findings: report.findings, skipped: report.skipped, notes: report.notes, counts: report.counts }, null, 2)
			});
			expect(report.findings, `${line}\n  - ${report.findings.join('\n  - ')}`).toEqual([]);
		});
	}
}
