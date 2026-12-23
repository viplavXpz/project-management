/**
 * TEMPORARY (UI fixes on the sales screens, 24 Dec): screenshots of the screens the 23 Dec visual
 * audit found wrong, at 1366x768 and 390x844, into test-results/ui-fix-sales. Not a test: it fails
 * at the end on purpose so CI keeps the artifact. Removed before the branch's last commit.
 */
import { expect, test, type Page } from '@playwright/test';
import { appendFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { callingOn, fakeSoftphone } from './calls';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB, actionTimeout: 8_000 });
test.describe.configure({ timeout: 20 * 60_000 });

const OUT = path.resolve('test-results', 'ui-fix-sales');
const SIZES = [
	{ name: 'd', width: 1366, height: 768 },
	{ name: 'm', width: 390, height: 844 }
] as const;

function note(line: string) {
	mkdirSync(OUT, { recursive: true });
	appendFileSync(path.join(OUT, 'notes.txt'), line + '\n');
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
		await this.page.waitForTimeout(350);
		await this.page.screenshot({ path: path.join(OUT, file), fullPage: true }).catch((e) => this.errors.push(`${file}: ${String(e).slice(0, 100)}`));
		const sideways = await this.page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth).catch(() => 0);
		const tall = await this.page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight).catch(() => 0);
		note(`${file} ${this.page.url().replace(WEB, '')} sideways=${sideways} pageScroll=${tall}`);
	}
	async view(name: string) {
		await this.page.waitForTimeout(300);
		await this.page.screenshot({ path: path.join(OUT, `${this.who}-${this.size}-${name}-view.png`) }).catch(() => {});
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
			await this.view(name);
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
			await this.view(`${name}-ERR`).catch(() => {});
		}
	}
	done() {
		note(`== ${this.who}-${this.size} errors: ${JSON.stringify(this.errors)}`);
	}
}

for (const size of SIZES) {
	test(`fix rep ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		await fakeSoftphone(page);
		await page.route('tel:*', (r) => r.abort());
		mkdirSync(OUT, { recursive: true });
		await page.setViewportSize({ width: size.width, height: size.height });
		const world = await uxWorld(request);
		const rep = world.people.rep;
		await signInAs(page, rep.email);
		const w = new Walk(page, 'rep', size.name);
		await w.step('needs-email-setup', async () => {
			const fx = world.fixtures.sales as unknown as { people: { id: string; owner_id: string | null }[] };
			const mine = fx.people.filter((x) => x.owner_id === rep.id && x.id !== world.detail.sales_person).slice(0, 3);
			const d = new Date(Date.now() + 2 * 86_400_000).toISOString().slice(0, 10);
			for (const [i, x] of mine.entries()) {
				await page.request.post(`/api/sales/people/${x.id}/status`, { data: i < 2 ? { code: 'CB', follow_up_on: d } : { code: 'DC' } });
			}
		});
		await w.at('today', '/sales/today');
		await w.step('needs-email-open', async () => {
			if (size.name === 'm') await page.getByTestId('needs-email-pill').click();
			await page.getByTestId('needs-email-show').click();
			await w.view('needs-email-open');
			await page.getByTestId('needs-email-wont-share').first().click();
			await page.waitForTimeout(400);
			await w.view('toast');
			await page.getByTestId('needs-email-hide').click().catch(() => {});
			await w.view('needs-email-pill');
		});
		await w.at('lead', `/sales/people/${world.detail.sales_person}`);
		await w.step('outcome', async () => {
			await page.getByTestId('log-outcome').first().click();
			await page.waitForTimeout(600);
			await w.view('outcome');
			const form = page.getByTestId('outcome-form');
			await form.getByTestId('status-MS').click();
			await page.waitForTimeout(600);
			await w.view('outcome-meeting');
			if (size.name === 'm') {
				await page.getByRole('dialog').evaluate((d) => (d.scrollTop = d.scrollHeight));
				await w.view('outcome-meeting-end');
			}
		});
		await w.step('book', async () => {
			await w.go(`/sales/people/${world.detail.sales_person}`);
			const name = (await page.getByRole('heading', { level: 1 }).first().innerText()).trim();
			await page.getByRole('button', { name: `More for ${name}`, exact: true }).first().click();
			await page.getByRole('menuitem', { name: 'Book meeting' }).click();
			await page.waitForTimeout(600);
			await w.view('book');
			await page.keyboard.press('Escape');
		});
		await w.at('people', '/sales/people');
		await w.step('people-bulk', async () => {
			await w.go('/sales/people');
			if (size.name === 'm') await page.getByTestId('phone-select').click();
			const picks = page.getByTestId('pick-row');
			await picks.nth(0).check();
			await picks.nth(1).check();
			await w.view('people-bulk');
		});
		await w.at('companies', '/sales/companies');
		await w.at('numbers', '/sales/numbers');
		await w.at('settings-email', '/settings/email');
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
		});
		await w.step('queue-all', async () => {
			await page.getByTestId('queue-all').click();
			await w.view('queue-list');
			await page.keyboard.press('Escape');
		});
		w.done();
	});

	test(`fix sales manager ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		mkdirSync(OUT, { recursive: true });
		await page.setViewportSize({ width: size.width, height: size.height });
		const world = await uxWorld(request);
		await signInAs(page, world.people.admin.email);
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
		await w.at('lead', `/sales/people/${world.detail.sales_person}`);
		await w.step('edit', async () => {
			await page.getByTestId('person-edit').click();
			await w.view('edit');
			await page.keyboard.press('Escape');
		});
		await w.step('lead-long', async () => {
			const r = await (await page.request.get('/api/sales/people?q=Maximilian')).json().catch(() => null);
			const id = r?.items?.[0]?.id ?? r?.rows?.[0]?.id ?? r?.people?.[0]?.id;
			if (id) await w.at('lead-long', `/sales/people/${id}`);
		});
		await w.at('companies', '/sales/companies');
		await w.at('inbox', '/sales/inbox');
		await w.at('numbers', '/sales/numbers');
		await w.at('team', '/sales/team');
		await w.at('imports', '/sales/imports');
		await w.at('import', `/sales/imports/${world.detail.sales_import}`);
		await w.at('parked', '/sales/parked');
		for (const s of ['statuses', 'day', 'board', 'reminders', 'whatsapp', 'email', 'reasons']) {
			await w.at(`settings-sales-${s}`, `/settings/sales/${s}`);
		}
		w.done();

		await signInAs(page, world.people.admin_takes_leads.email);
		const a = new Walk(page, 'admin-sales', size.name);
		await a.at('team', '/sales/team');
		a.done();
	});
}

test('zz keep the artifact', async () => {
	await new Promise((r) => setTimeout(r, 1000));
	expect(API, 'fails on purpose so CI keeps the screenshots').toBe('keep');
});
