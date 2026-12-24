/**
 * TEMPORARY (UI visual audit round 3, 24 Dec): screenshots of every main screen, per role, at 1366x768 and
 * 390x844, into test-results/ui-audit. Not a test: it fails at the end on purpose so CI keeps the
 * artifact. Removed after the audit.
 */
import { expect, test, type Page } from '@playwright/test';
import { appendFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { callingOn, fakeSoftphone } from './calls';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB, actionTimeout: 8_000 });
test.describe.configure({ timeout: 30 * 60_000 });

const OUT = path.resolve('test-results', 'ui-audit');
const SIZES = [
	{ name: 'd', width: 1366, height: 768 },
	{ name: 'm', width: 390, height: 844 }
] as const;

function note(line: string) {
	mkdirSync(OUT, { recursive: true });
	appendFileSync(path.join(OUT, 'notes.txt'), line + '\n');
}

function measure() {
	const root = document.documentElement;
	const vis = (e: Element) => {
		const s = getComputedStyle(e);
		const r = e.getBoundingClientRect();
		return s.display !== 'none' && s.visibility !== 'hidden' && r.width > 1 && r.height > 1;
	};
	const small: string[] = [];
	const short: string[] = [];
	for (const e of Array.from(document.querySelectorAll('button, a[href], [role="button"], input, select'))) {
		if (!vis(e)) continue;
		const r = e.getBoundingClientRect();
		const name = ((e as HTMLElement).innerText || e.getAttribute('aria-label') || '').trim().replace(/\s+/g, ' ').slice(0, 30);
		if (r.width < 24 || r.height < 24) small.push(`${e.tagName.toLowerCase()} "${name}" ${Math.round(r.width)}x${Math.round(r.height)}`);
		else if (e.tagName === 'BUTTON' && r.height < 34) short.push(`"${name}" h${Math.round(r.height)}`);
	}
	const tiny: string[] = [];
	const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
	while (w.nextNode()) {
		const p = w.currentNode.parentElement;
		const t = (w.currentNode.textContent ?? '').trim();
		if (!p || !t || !vis(p)) continue;
		const fs = parseFloat(getComputedStyle(p).fontSize);
		if (fs > 0 && fs < 12) tiny.push(`${fs}px "${t.slice(0, 24)}"`);
	}
	// Text cut by overflow (ellipsis or clipped).
	const clipped: string[] = [];
	for (const e of Array.from(document.querySelectorAll('body *'))) {
		const el = e as HTMLElement;
		if (!el.childElementCount && el.innerText && el.scrollWidth > el.clientWidth + 2 && vis(el)) {
			const s = getComputedStyle(el);
			if (s.overflow.includes('hidden') || s.textOverflow === 'ellipsis') clipped.push(`"${el.innerText.trim().slice(0, 40)}"`);
		}
	}
	return {
		sideways: root.scrollWidth > root.clientWidth + 1 ? `${root.scrollWidth}/${root.clientWidth}` : null,
		small: small.slice(0, 15),
		smallCount: small.length,
		short: short.slice(0, 15),
		tiny: Array.from(new Set(tiny)).slice(0, 10),
		clipped: clipped.slice(0, 10)
	};
}

class Walk {
	errors: string[] = [];
	constructor(
		public page: Page,
		public who: string,
		public size: string
	) {}
	async shot(name: string) {
		const file = `${this.who}-${this.size}-${name}.png`;
		const page = this.page;
		await page.waitForTimeout(350);
		await page.screenshot({ path: path.join(OUT, file), fullPage: true }).catch((e) => this.errors.push(`${file}: shot ${String(e).slice(0, 100)}`));
		const m = await page.evaluate(measure).catch(() => null);
		if (m) note(`${file} ${page.url().replace(WEB, '')} ${JSON.stringify(m)}`);
	}
	/** A window-only shot too (floating things in place). */
	async view(name: string) {
		const file = `${this.who}-${this.size}-${name}-view.png`;
		await this.page.screenshot({ path: path.join(OUT, file) }).catch(() => {});
	}
	async go(p: string) {
		await this.page.goto(p, { waitUntil: 'domcontentloaded' });
		await this.page.locator('html[data-hydrated]').waitFor({ timeout: 20_000 }).catch(() => {});
		await this.page.waitForLoadState('networkidle', { timeout: 6_000 }).catch(() => {});
	}
	async at(name: string, p: string, also?: () => Promise<void>) {
		try {
			await this.go(p);
			await this.shot(name);
			if (also) await also();
		} catch (e) {
			this.errors.push(`${name} (${p}): ${String(e).slice(0, 200)}`);
			await this.shot(`${name}-ERR`).catch(() => {});
		}
	}
	async step(name: string, fn: () => Promise<void>) {
		try {
			await fn();
		} catch (e) {
			this.errors.push(`${name}: ${String(e).slice(0, 200)}`);
			await this.shot(`${name}-ERR`).catch(() => {});
		}
	}
	done() {
		note(`== ${this.who}-${this.size} errors: ${JSON.stringify(this.errors)}`);
	}
}

async function start(page: Page, request: Parameters<typeof uxWorld>[0], size: (typeof SIZES)[number]) {
	mkdirSync(OUT, { recursive: true });
	await page.setViewportSize({ width: size.width, height: size.height });
	return uxWorld(request);
}

function weekAgo(today: string) {
	const [y, m, d] = today.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d - 3)).toISOString().slice(0, 10);
}

for (const size of SIZES) {
	test(`audit signed out ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		const w = new Walk(page, 'out', size.name);
		await w.at('sign-in', '/sign-in');
		await w.step('sign-in-bad', async () => {
			await page.getByLabel('Email or WhatsApp number').fill('not an address');
			await page.getByRole('button', { name: 'Send me a code' }).click();
			await page.waitForTimeout(800);
			await w.shot('sign-in-bad');
		});
		await w.step('sign-in-code', async () => {
			await w.go('/sign-in');
			await page.getByLabel('Email or WhatsApp number').fill(world.people.admin.email);
			await page.getByRole('button', { name: 'Send me a code' }).click();
			await page.waitForURL(/\/sign-in\/code/);
			await w.shot('sign-in-code');
			await page.getByLabel('6-digit code').fill('000000');
			await page.waitForTimeout(1500);
			await w.shot('sign-in-code-wrong');
		});
		await w.at('unsubscribe', '/unsubscribe');
		await w.at('return-to', `/projects/${world.detail.project}`);
		w.done();
	});

	test(`audit admin studio ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		await signInAs(page, world.people.admin.email);
		const w = new Walk(page, 'admin', size.name);
		const p = world.detail.project;
		// Long names: a project and a company of the studio.
		let longProject = '';
		await w.step('long-project', async () => {
			const company = (await (await page.request.get('/api/companies')).json()).items[0].id;
			const made = await page.request.post('/api/projects', {
				data: { company_id: company, code: 'LONG-NAME-PROJECT-2026', name: 'Aurora Grand Hotel and Residences — Phase Two exterior flythrough, lobby stills and the night-time hero shots for the international launch' }
			});
			longProject = (await made.json()).id;
		});
		await w.at('home', '/', async () => {
			await w.view('home');
		});
		await w.at('my-work', '/my-work');
		await w.at('notifications', '/notifications');
		await w.step('find', async () => {
			await w.go('/');
			await page.getByRole('button', { name: /^Find\b/ }).filter({ visible: true }).first().click();
			await page.keyboard.type('al');
			await page.waitForTimeout(1200);
			await w.view('find-results');
			await page.keyboard.press('Control+a');
			await page.keyboard.type('zzqqx');
			await page.waitForTimeout(1200);
			await w.view('find-none');
			await page.keyboard.press('Escape');
		});
		await w.step('find-failed', async () => {
			await page.route('**/api/find**', (r) => r.fulfill({ status: 500, body: '{}' }));
			await page.getByRole('button', { name: /^Find\b/ }).filter({ visible: true }).first().click();
			await page.keyboard.type('lumen');
			await page.waitForTimeout(1500);
			await w.view('find-failed');
			await page.keyboard.press('Escape');
			await page.unroute('**/api/find**');
		});
		await w.at('projects', '/projects');
		await w.at('projects-new', '/projects/new');
		await w.at('project', `/projects/${p}`, async () => w.view('project'));
		await w.at('project-versions', `/projects/${p}/versions`);
		await w.at('project-files', `/projects/${p}/files`);
		await w.at('project-history', `/projects/${p}/history`);
		await w.at('project-people', `/projects/${p}/people`);
		if (longProject) await w.at('project-long', `/projects/${longProject}`);
		await w.at('project-client', `/projects/${world.detail.client_project}`);
		await w.at('review-room', `/projects/${world.detail.review_room.project_id}/versions/${world.detail.review_room.version_id}`, async () => w.view('review-room'));
		await w.at('schedule', '/schedule');
		await w.at('schedule-month', `/schedule?view=person&zoom=month&from=${weekAgo(world.today)}`);
		await w.at('schedule-project', `/schedule?view=project&zoom=month&from=${weekAgo(world.today)}`);
		await w.step('company', async () => {
			const company = (await (await page.request.get('/api/companies')).json()).items[0].id;
			await w.at('company', `/companies/${company}`);
		});
		await w.at('company-sales', `/companies/${world.detail.sales_company}`);
		for (const s of ['people', 'roles', 'clients', 'calendar', 'health', 'ai-helper', 'audit', 'setup', 'notifications', 'email']) {
			await w.at(`settings-${s}`, `/settings/${s}`);
		}
		await w.at('settings-role', `/settings/roles/${world.detail.role}`);
		await w.at('settings-person-data', `/settings/people/${world.detail.studio_person}/data`);
		await w.at('help', '/help');
		await w.at('help-sharing', '/help/sharing-and-qc');
		await w.at('help-correcting', '/help/correcting-recorded-decisions');
		await w.at('not-found', '/no-such-page');
		// Loading and error states on a client-side move.
		await w.step('loading', async () => {
			await w.go('/my-work');
			await page.route('**/projects/__data.json**', async (r) => {
				await new Promise((res) => setTimeout(res, 6000));
				await r.continue().catch(() => {});
			});
			await page.evaluate(() => {
				const a = document.createElement('a');
				a.href = '/projects';
				document.body.appendChild(a);
				a.click();
			});
			await page.waitForTimeout(1200);
			await w.view('loading');
			await page.unroute('**/projects/__data.json**');
		});
		await w.step('error', async () => {
			await w.go('/my-work');
			await page.route('**/notifications/__data.json**', (r) => r.fulfill({ status: 500, body: 'boom' }));
			await page.evaluate(() => {
				const a = document.createElement('a');
				a.href = '/notifications';
				document.body.appendChild(a);
				a.click();
			});
			await page.waitForTimeout(2000);
			await w.shot('error-500');
			await page.unroute('**/notifications/__data.json**');
		});
		// Account menu / phone More sheet.
		await w.step('more', async () => {
			await w.go('/');
			if (size.name === 'm') {
				await page.locator('nav[data-bottom-bar]').getByRole('button', { name: /^More\b/ }).click();
			} else {
				await page.getByRole('button', { name: new RegExp(world.people.admin.name) }).first().click();
			}
			await page.waitForTimeout(500);
			await w.view('menu');
			await page.keyboard.press('Escape');
		});
		await w.step('sidebar-folded', async () => {
			if (size.name === 'm') return;
			await w.go('/projects');
			await page.getByRole('button', { name: 'Fold the sidebar' }).click();
			await page.waitForTimeout(400);
			await w.view('projects-folded');
			await page.getByRole('button', { name: 'Open the sidebar' }).click();
		});
		w.done();
	});

	test(`audit studio roles ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		const p = world.detail.project;
		const fix = (world.fixtures.my_work as { fix: { version: string } }).fix.version;

		await signInAs(page, world.people.lead_artist.email);
		let w = new Walk(page, 'lead', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work');
		await w.at('projects', '/projects');
		await w.at('project', `/projects/${p}`);
		await w.step('milestone-panel', async () => {
			await page.locator('[data-testid="milestone"][data-name="Modelling"]').getByTestId('open-milestone').click();
			await page.waitForTimeout(600);
			await w.view('milestone-panel');
			await page.keyboard.press('Escape');
		});
		await w.at('review-room', `/projects/${p}/versions/${fix}`, async () => w.view('review-room'));
		await w.at('schedule', `/schedule?view=person&zoom=month&from=${weekAgo(world.today)}`);
		await w.at('schedule-week', `/schedule`);
		await w.at('settings-clients', '/settings/clients');
		await w.at('notifications', '/notifications');
		w.done();

		await signInAs(page, world.people.artist.email);
		w = new Walk(page, 'artist', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work');
		await w.at('projects', '/projects');
		await w.at('project', `/projects/${p}`);
		await w.at('review-room', `/projects/${p}/versions/${fix}`);
		w.done();

		await signInAs(page, world.people.meera.email);
		w = new Walk(page, 'meera', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work', async () => w.view('my-work'));
		w.done();

		await signInAs(page, world.people.freelancer.email);
		w = new Walk(page, 'freelancer', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work');
		await w.at('projects', '/projects');
		await w.step('first-project', async () => {
			const link = await page.locator('main a[href^="/projects/"]').first().getAttribute('href');
			if (link) {
				await w.at('project', link);
				await w.at('project-files', `${link}/files`);
			}
		});
		await w.at('help', '/help');
		w.done();

		await signInAs(page, world.people.client.email);
		w = new Walk(page, 'client', size.name);
		const cp = world.detail.client_project;
		await w.at('home', '/', async () => w.view('home'));
		await w.at('project', `/projects/${cp}`);
		await w.at('project-files', `/projects/${cp}/files`);
		await w.at('project-history', `/projects/${cp}/history`);
		await w.at('project-people', `/projects/${cp}/people`);
		await w.at('review-room', `/projects/${world.detail.client_review_room.project_id}/versions/${world.detail.client_review_room.version_id}`, async () => w.view('review-room'));
		await w.at('notifications', '/notifications');
		await w.at('help', '/help');
		await w.at('settings-notifications', '/settings/notifications');
		await w.at('projects-redirect', '/projects');
		w.done();
	});

	test(`audit rep ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		await fakeSoftphone(page);
		await page.route('tel:*', (r) => r.abort());
		const world = await start(page, request, size);
		const rep = world.people.rep;
		await signInAs(page, rep.email);
		const w = new Walk(page, 'rep', size.name);
		// Three of the rep's leads need an email (call back, discovery done).
		await w.step('needs-email-setup', async () => {
			const fx = world.fixtures.sales as unknown as { people: { id: string; owner_id: string | null }[] };
			const mine = fx.people.filter((x) => x.owner_id === rep.id && x.id !== world.detail.sales_person).slice(0, 3);
			const d = new Date(Date.now() + 2 * 86_400_000).toISOString().slice(0, 10);
			for (const [i, x] of mine.entries()) {
				await page.request.post(`/api/sales/people/${x.id}/status`, { data: i < 2 ? { code: 'CB', follow_up_on: d } : { code: 'DC' } });
			}
		});
		await w.at('today', '/sales/today', async () => {
			await w.view('today');
		});
		await w.step('needs-email-open', async () => {
			// It may start folded (a pill): unfold it to the card first.
			const pill = page.getByTestId('needs-email-pill');
			if (await pill.isVisible().catch(() => false)) {
				await w.view('needs-email-folded');
				await pill.click();
				await page.waitForTimeout(400);
				await w.view('needs-email-card');
			}
			await page.getByTestId('needs-email-show').click();
			await page.waitForTimeout(600);
			await w.view('needs-email-open');
			await w.shot('needs-email-open');
			await page.getByTestId('needs-email-wont-share').first().click();
			await page.waitForTimeout(500);
			await w.view('toast');
			if (size.name === 'm') {
				await page.getByTestId('needs-email-close').click().catch(() => {});
				await page.waitForTimeout(400);
				await w.view('toast-after-sheet');
			}
			await page.getByTestId('needs-email-hide').click().catch(() => {});
			await page.waitForTimeout(300);
			await w.view('needs-email-pill');
		});
		await w.at('lead', `/sales/people/${world.detail.sales_person}`, async () => w.view('lead'));
		await w.step('outcome', async () => {
			await page.getByTestId('log-outcome').first().click();
			await page.waitForTimeout(600);
			await w.view('outcome');
			await w.shot('outcome');
			const form = page.getByTestId('outcome-form');
			await form.getByTestId('status-MS').click().catch(() => {});
			await page.waitForTimeout(400);
			await w.view('outcome-meeting');
			await page.keyboard.press('Escape');
		});
		await w.step('book', async () => {
			await w.go(`/sales/people/${world.detail.sales_person}`);
			const name = (await page.getByRole('heading', { level: 1 }).first().innerText()).trim();
			await page.getByRole('button', { name: `More for ${name}`, exact: true }).first().click();
			await page.waitForTimeout(300);
			await w.view('lead-menu');
			await page.getByRole('menuitem', { name: 'Book meeting' }).click();
			await page.waitForTimeout(600);
			await w.view('book');
			await page.keyboard.press('Escape');
		});
		await w.at('people', '/sales/people', async () => {
			await w.view('people');
		});
		await w.step('people-filters', async () => {
			await page.getByTestId('filters-button').click();
			await page.waitForTimeout(500);
			await w.view('people-filters');
			await page.keyboard.press('Escape');
		});
		await w.step('people-bulk', async () => {
			await w.go('/sales/people');
			if (size.name === 'm') {
				await page.getByTestId('phone-select').click();
				await page.waitForTimeout(400);
				await w.view('people-select-mode');
			}
			const picks = page.getByTestId('pick-row');
			await picks.nth(0).check();
			await picks.nth(1).check();
			await page.waitForTimeout(400);
			await w.view('people-bulk');
			await w.shot('people-bulk');
		});
		await w.at('companies', '/sales/companies');
		await w.at('inbox', '/sales/inbox');
		await w.at('numbers', '/sales/numbers');
		await w.at('settings-email', '/settings/email');
		await w.at('help', '/help');
		for (const g of ['calling-a-lead', 'logging-a-call', 'booking-a-meeting']) await w.at(`help-${g}`, `/help/${g}`);
		await w.step('today-error', async () => {
			await page.route('**/api/sales/today**', (r) => r.fulfill({ status: 500, body: '{}' }));
			await w.go('/sales/today');
			await page.waitForTimeout(1500);
			await w.shot('today-error');
			await page.unroute('**/api/sales/today**');
		});
		// A call: the card over the lead page.
		await w.step('call', async () => {
			await callingOn(request, rep.id);
			const ids = ((await (await page.request.get('/api/sales/today')).json()) as { sections?: { rows?: { id: string }[] }[]; rows?: { id: string }[] }) ?? {};
			let id = world.detail.sales_person;
			const anyRows = (ids.sections ?? []).flatMap((s) => s.rows ?? []).concat(ids.rows ?? []);
			if (anyRows[0]?.id) id = anyRows[0].id;
			await w.go(`/sales/people/${id}?call=1&queue=today`);
			await page.getByTestId('call-card').waitFor({ timeout: 10_000 }).catch(() => {});
			await page.waitForTimeout(800);
			await w.view('call-dialling');
			await page.evaluate(() => (window as unknown as { __ring?: (s: string, n: string) => void }).__ring?.('', ''));
			await page.waitForTimeout(1200);
			await w.view('call-on');
			await w.shot('call-on');
		});
		await w.step('queue-all', async () => {
			// A phone has no "All n" list (QueueBar.svelte shows it from a laptop only): shoot its bar.
			if (size.name === 'm') {
				note(`rep-m queue-all buttons: ${await page.getByTestId('queue-all').count()}`);
				await w.view('queue-list-phone');
				return;
			}
			await page.getByTestId('queue-all').click();
			await page.waitForTimeout(500);
			await w.view('queue-list');
			await page.keyboard.press('Escape');
		});
		// "Call from my phone" (the way reps call now), last: it leaves an unlogged call behind.
		await w.step('my-phone-call', async () => {
			await w.go(`/sales/people/${world.detail.sales_person}?queue=today`);
			await w.view('queue-bar');
			await page.getByTestId('call-main').click();
			await page.waitForTimeout(800);
			await w.view('my-phone-call');
			await w.shot('my-phone-call');
			await page.keyboard.press('Escape');
			await page.waitForTimeout(400);
			await w.go('/sales/today');
			await w.view('today-unlogged');
		});
		w.done();
	});

	test(`audit my phone ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		await page.route('tel:*', (r) => r.abort());
		const world = await start(page, request, size);
		await signInAs(page, world.people.rep.email);
		const w = new Walk(page, 'myphone', size.name);
		await w.step('my-phone-call', async () => {
			await w.go(`/sales/people/${world.detail.sales_person}?queue=today`);
			await w.view('lead-queue');
			await page.getByTestId('call-main').click();
			await page.waitForTimeout(1000);
			await w.view('after-dial');
			await w.shot('after-dial');
			await w.go(`/sales/people/${world.detail.sales_person}?queue=today`);
			await page.waitForTimeout(800);
			await w.view('after-reload');
			await w.go('/sales/today');
			await page.waitForTimeout(800);
			await w.view('today-unlogged');
			await w.shot('today-unlogged');
		});
		w.done();
	});

	test(`audit sales manager ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		await signInAs(page, world.people.admin.email);
		// Long names in sales.
		await page.request.post('/api/sales/people', {
			data: {
				name: 'Maximilian Alexander Konstantin von Hohenzollern-Sigmaringen',
				company_name: 'International Luxury Watchmakers and Jewellery Manufacturing Consortium Private Limited',
				phones: [{ raw: '+91 98765 43210', is_main: true }]
			}
		});
		await signInAs(page, world.people.sales_lead.email);
		const w = new Walk(page, 'manager', size.name);
		await w.at('today', '/sales/today');
		await w.at('people', '/sales/people');
		await w.step('people-search-none', async () => {
			await w.go('/sales/people?q=zzzzqqq');
			await w.shot('people-empty');
		});
		await w.at('lead', `/sales/people/${world.detail.sales_person}`);
		await w.step('lead-long', async () => {
			const r = await (await page.request.get('/api/sales/people?q=Maximilian')).json().catch(() => null);
			const id = r?.items?.[0]?.id ?? r?.rows?.[0]?.id ?? r?.people?.[0]?.id;
			if (id) await w.at('lead-long', `/sales/people/${id}`);
			else note(`lead-long: no id in ${JSON.stringify(r).slice(0, 300)}`);
		});
		await w.at('companies', '/sales/companies');
		await w.at('company', `/companies/${world.detail.sales_company}`);
		await w.at('inbox', '/sales/inbox');
		await w.at('numbers', '/sales/numbers');
		await w.at('team', '/sales/team');
		await w.at('imports', '/sales/imports');
		await w.at('import', `/sales/imports/${world.detail.sales_import}`);
		await w.at('parked', '/sales/parked');
		for (const s of ['statuses', 'day', 'team', 'calling', 'whatsapp', 'email', 'reminders', 'board', 'reasons']) {
			await w.at(`settings-sales-${s}`, `/settings/sales/${s}`);
		}
		await w.at('settings-setup', '/settings/setup');
		await w.at('settings-email', '/settings/email');
		w.done();

		await signInAs(page, world.people.admin_takes_leads.email);
		const a = new Walk(page, 'admin-sales', size.name);
		await a.at('today', '/sales/today');
		await a.at('home', '/');
		await a.at('team', '/sales/team');
		a.done();
	});

	test(`audit closer ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		const rep = world.people.rep;
		const closer = world.people.rep_b;
		// The sales manager makes rep B the closer.
		await signInAs(page, world.people.sales_lead.email);
		const now = await (await page.request.get('/api/sales/settings/follow-ups')).json().catch(() => ({}));
		const put = await page.request.put('/api/sales/settings/follow-ups', { data: { ...now, closer_id: closer.id } });
		note(`closer put ${put.status()} ${(await put.text()).slice(0, 200)}`);
		// Rep A books discovery on two of his leads: they go to the closer.
		await signInAs(page, rep.email);
		const fx = world.fixtures.sales as unknown as { people: { id: string; owner_id: string | null }[] };
		const mine = fx.people.filter((x) => x.owner_id === rep.id && x.id !== world.detail.sales_person).slice(3, 5);
		for (const x of mine) {
			const r = await page.request.post(`/api/sales/people/${x.id}/status`, { data: { code: 'DC' } });
			note(`DC ${x.id} ${r.status()} ${(await r.text()).slice(0, 160)}`);
		}
		await page.waitForTimeout(3000);
		const r = new Walk(page, 'rep-dc', size.name);
		if (mine[0]) await r.at('lead-gone-to-closer', `/sales/people/${mine[0].id}`, async () => r.view('lead-gone-to-closer'));
		await r.at('today', '/sales/today');
		r.done();
		await signInAs(page, closer.email);
		const w = new Walk(page, 'closer', size.name);
		await w.at('today', '/sales/today', async () => w.view('today'));
		await w.at('people', '/sales/people');
		if (mine[0]) await w.at('lead', `/sales/people/${mine[0].id}`, async () => w.view('lead'));
		await w.step('closer-outcome', async () => {
			await page.getByTestId('log-outcome').first().click();
			await page.waitForTimeout(600);
			await w.view('outcome');
			await page.keyboard.press('Escape');
		});
		await w.at('numbers', '/sales/numbers');
		await w.at('inbox', '/sales/inbox');
		await w.at('home', '/');
		w.done();
	});

	test(`audit empty studio ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		await signInAs(page, world.people.limited_artist.email);
		const w = new Walk(page, 'limited', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work');
		await w.at('projects', '/projects');
		await w.at('schedule', '/schedule');
		await w.at('notifications', '/notifications');
		w.done();
	});
}

test('zz keep the artifact', async () => {
	await new Promise((r) => setTimeout(r, 1000));
	expect(API, 'fails on purpose so CI keeps the screenshots').toBe('keep');
});
