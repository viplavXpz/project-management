/**
 * TEMPORARY (UI fixes on the shared components, 24 Dec): screenshots of the screens the 23 Dec
 * visual audit found wrong in the shell, the shared text and the company page, and a few others
 * that use the changed components, at 1366x768 and 390x844, into test-results/ui-fix-shared. Not
 * a test: it fails at the end on purpose so CI keeps the artifact. Removed before the branch's
 * last commit.
 */
import { expect, test, type Page } from '@playwright/test';
import { appendFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB, actionTimeout: 8_000 });
test.describe.configure({ timeout: 20 * 60_000 });

const OUT = path.resolve('test-results', 'ui-fix-shared');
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
		note(`${file} ${this.page.url().replace(WEB, '')} sideways=${sideways}`);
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
			await this.view(`${name}-ERR`).catch(() => {});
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
	/** What a text says, to read the spaces that were missing. */
	async text(name: string, sel: string) {
		const t = await this.page.locator(sel).allInnerTexts().catch(() => []);
		note(`${this.who}-${this.size} ${name}: ${JSON.stringify(t.slice(0, 6))}`);
	}
	done() {
		note(`== ${this.who}-${this.size} errors: ${JSON.stringify(this.errors)}`);
	}
}

for (const size of SIZES) {
	test(`shared admin ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		await page.setViewportSize({ width: size.width, height: size.height });
		const world = await uxWorld(request);
		await signInAs(page, world.people.admin.email);
		const w = new Walk(page, 'admin', size.name);
		const p = world.detail.project;
		await w.at('home', '/');
		await w.step('find', async () => {
			await page.getByRole('button', { name: /^Find\b/ }).filter({ visible: true }).first().click();
			await page.keyboard.type('al');
			await page.waitForTimeout(1500);
			await w.view('find-results');
			await w.text('find-rows', '[role="option"]');
			await page.keyboard.press('Escape');
		});
		await w.at('projects', '/projects', async () => w.text('phone-dates', 'main li'));
		await w.at('project-versions', `/projects/${p}/versions`, async () => w.text('internal', '.empty-name'));
		await w.at('company-sales', `/companies/${world.detail.sales_company}`);
		await w.step('company-first', async () => {
			const company = (await (await page.request.get('/api/companies')).json()).items[0].id;
			await w.at('company', `/companies/${company}`);
		});
		await w.at('settings-people', '/settings/people');
		await w.at('settings-roles', '/settings/roles');
		await w.at('settings-setup', '/settings/setup');
		await w.at('help', '/help');
		await w.at('not-found', '/no-such-page');
		await w.at('schedule', '/schedule');
		await w.at('project', `/projects/${p}`);
		await w.at('notifications', '/notifications');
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
		await w.step('more', async () => {
			await w.go('/');
			if (size.name === 'm') {
				await page.locator('nav[data-bottom-bar]').getByRole('button', { name: /^More\b/ }).click();
				await page.waitForTimeout(500);
				await w.view('menu');
				await page.keyboard.press('Escape');
			}
		});
		await w.step('sidebar-folded', async () => {
			if (size.name === 'm') return;
			await w.go('/projects');
			await page.getByRole('button', { name: 'Fold the sidebar' }).click();
			await page.waitForTimeout(400);
			await w.view('projects-folded');
			await page.locator('[data-nav-item] .rail-count').first().screenshot({ path: path.join(OUT, `admin-${size.name}-rail-count.png`) }).catch(() => {});
			await page.getByRole('button', { name: 'Open the sidebar' }).click();
		});
		w.done();
	});

	test(`shared roles ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		await page.setViewportSize({ width: size.width, height: size.height });
		const world = await uxWorld(request);

		await signInAs(page, world.people.sales_lead.email);
		let w = new Walk(page, 'manager', size.name);
		await w.at('today', '/sales/today');
		await w.at('settings-setup', '/settings/setup');
		await w.at('parked', '/sales/parked', async () => w.text('parked', '[data-testid="parked-row"]'));
		await w.at('companies', '/sales/companies');
		await w.at('people', '/sales/people');
		await w.at('company', `/companies/${world.detail.sales_company}`);
		await w.at('team', '/sales/team');
		w.done();

		await signInAs(page, world.people.rep.email);
		w = new Walk(page, 'rep', size.name);
		await w.at('help', '/help');
		await w.at('companies', '/sales/companies');
		await w.at('people', '/sales/people');
		w.done();

		await signInAs(page, world.people.lead_artist.email);
		w = new Walk(page, 'lead', size.name);
		await w.at('home', '/');
		await w.at('project-plan', `/projects/${world.detail.project}`);
		w.done();

		await signInAs(page, world.people.meera.email);
		w = new Walk(page, 'meera', size.name);
		await w.at('my-work', '/my-work');
		w.done();

		await signInAs(page, world.people.client.email);
		w = new Walk(page, 'client', size.name);
		await w.at('project-people', `/projects/${world.detail.client_project}/people`, async () => w.text('you', 'strong'));
		await w.at('help', '/help', async () => w.text('who', '.who'));
		await w.at('home', '/');
		w.done();
	});
}

test('zz keep the artifact', async () => {
	expect(API, 'fails on purpose so CI keeps the screenshots').toBe('keep');
});
