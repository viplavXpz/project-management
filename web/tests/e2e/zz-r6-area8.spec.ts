/**
 * TEMPORARY (round 6, area 8): screenshots and measures of the sales web fixes at 1366x768 and
 * 390x844. Deleted before the final commit. The last test fails on purpose so CI keeps
 * test-results (the shots) as an artifact.
 */
import { appendFileSync, mkdirSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { hydrated, istDay, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });
test.describe.configure({ mode: 'serial' });

const DIR = 'test-results/r6-area8';
mkdirSync(DIR, { recursive: true });
const note = (s: string) => appendFileSync(`${DIR}/notes.txt`, `${s}\n`);
const shot = (page: Page, name: string, full = false) => page.screenshot({ path: `${DIR}/${name}.png`, fullPage: full });

let f: SalesFixture;
const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);
const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok()).toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

async function go(page: Page, path: string) {
	await page.goto(path);
	await hydrated(page);
}

for (const [tag, size] of [['d', D], ['m', M]] as const) {
	test(`banner, outcome form, bulk panels (${tag})`, async ({ page }) => {
		await page.setViewportSize(size);
		await signInAs(page, f.rep_a.email);
		const p = mine()[0];
		await go(page, `/sales/people/${p.id}`);
		await page.getByTestId('call-main').click();
		const card = page.getByTestId('outcome-form');
		await expect(card).toBeVisible();
		await card.getByTestId('toggle-no-answer').click();
		await shot(page, `rep-${tag}-noanswer`);
		await card.getByTestId('call-back-on').click();
		await card.getByTestId('callback').getByTestId('chip-Tomorrow').click();
		await shot(page, `rep-${tag}-callbackon`);
		const boxes = await Promise.all(['wrapup-save', 'didnt-call', 'call-again', 'whatsapp-instead', 'call-back-on'].map(async (id) => [id, await card.getByTestId(id).boundingBox()] as const));
		note(`${tag} outcome foot: ${boxes.map(([id, b]) => `${id}@${Math.round(b?.x ?? -1)},${Math.round(b?.y ?? -1)} w${Math.round(b?.width ?? 0)}`).join(' ')}`);
		note(`${tag} heading: ${await card.getByRole('heading', { level: 2 }).first().innerText()}`);

		// The banner on Leads.
		await go(page, '/sales/people');
		const banner = page.getByTestId('wrapup-banner');
		await expect(banner).toBeVisible();
		note(`${tag} banner link: "${await page.getByTestId('wrapup-banner-open').innerText()}"`);
		await shot(page, `rep-${tag}-people-banner`);

		// Bulk: tick two, Next action then Status.
		if (tag === 'm') await page.getByTestId('phone-select').click();
		await page.getByTestId('pick-row').nth(0).check();
		await page.getByTestId('pick-row').nth(1).check();
		await page.getByTestId('bulk-follow_up').click();
		await expect(page.getByTestId('bulk-apply')).toBeVisible();
		await page.waitForTimeout(600);
		note(`${tag} bulk next empty button: "${await page.getByTestId('bulk-apply').innerText()}" class=${await page.getByTestId('bulk-apply').getAttribute('class')}`);
		await shot(page, `rep-${tag}-bulk-nextaction`);
		const pop = page.locator('.ui-popover.bulk-pop');
		const x = await pop.locator('.ui-popover__close').boundingBox();
		const lbl = await pop.locator('label').first().boundingBox();
		note(`${tag} bulk next: X y=${x?.y} h=${x?.height}; label y=${lbl?.y} h=${lbl?.height}`);
		try {
			await page.getByRole('button', { name: /New next action day/ }).first().click();
			await page.getByRole('button', { name: /^\w+day, \d+ \w+ \d{4}$/ }).and(page.locator(':not([disabled])')).nth(10).click({ timeout: 5000 });
			await page.waitForTimeout(400);
			note(`${tag} bulk next with day: "${await page.getByTestId('bulk-apply').innerText()}"`);
			await shot(page, `rep-${tag}-bulk-nextaction-day`);
		} catch (e) {
			note(`${tag} day pick failed: ${String(e).slice(0, 200)}`);
		}
		await page.keyboard.press('Escape');
		await page.keyboard.press('Escape');
		await page.getByTestId('bulk-status').click();
		await expect(page.getByTestId('bulk-status-apply')).toBeVisible();
		await page.waitForTimeout(600);
		await shot(page, `rep-${tag}-bulk-status`);
	});

	test(`manager lead page and table (${tag})`, async ({ page }) => {
		await page.setViewportSize(size);
		await signInAs(page, f.lead.email);
		// A lead with colleagues at its company.
		const byCo = new Map<string, string[]>();
		for (const p of f.people) byCo.set(p.company_id, [...(byCo.get(p.company_id) ?? []), p.id]);
		const id = [...byCo.values()].find((ids) => ids.length >= 3)?.[0] ?? f.people[0].id;
		await go(page, `/sales/people/${id}`);
		const names = await page.getByTestId('brief-company').locator('li, .row, [href^="/sales/people/"]').allInnerTexts().catch(() => []);
		note(`${tag} brief company rows: ${JSON.stringify(names)}`);
		const coText = await page.getByTestId('brief-company').innerText();
		note(`${tag} brief company text: ${JSON.stringify(coText)}`);
		const hd = page.locator('header.hd');
		const h1 = (await hd.boundingBox())?.height;
		await shot(page, `mgr-${tag}-lead`);
		if (tag === 'd') {
			await page.getByTestId('log-outcome').click();
			await expect(page.getByTestId('outcome-form')).toBeVisible();
			const h2 = (await hd.boundingBox())?.height;
			note(`d header height closed=${h1} open=${h2}`);
			await shot(page, `mgr-d-lead-form-open`);
		} else {
			const name = await page.locator('h1').boundingBox();
			const num = await page.locator('.side .num-btn').first().boundingBox();
			const numText = await page.locator('.side .num-btn').first().evaluate((e) => {
				const r = document.createRange();
				r.selectNodeContents(e);
				return r.getClientRects()[0]?.x ?? -1;
			});
			note(`m name x=${name?.x} number btn x=${num?.x} text x=${numText}`);
		}

		// Last notes on a few leads, so the Last note column has words (B21's widths).
		for (const p of f.people.slice(0, 6)) {
			const r = await page.request.post(`/api/sales/people/${p.id}/notes`, { data: { text: 'Prefers WhatsApp to calls, send the showreel first' } });
			note(`note ${r.status()}`);
		}
		await go(page, '/sales/people');
		await expect(page.getByTestId('data-table')).toBeVisible();
		if (tag === 'd') {
			const widths = await page.locator('[role="columnheader"][data-col]').evaluateAll((hs) => hs.map((h) => `${(h as HTMLElement).dataset.col}=${Math.round(h.getBoundingClientRect().width)}`));
			const sc = await page.locator('.scroller').evaluate((e) => `${e.scrollWidth}/${e.clientWidth}`);
			note(`d manager columns: ${widths.join(' ')} scroll ${sc}`);
		}
		await shot(page, `mgr-${tag}-people`);
		await page.getByTestId('people-search').fill('zzqqxx');
		await expect(page.getByTestId('clear-search')).toBeVisible();
		const bar = await page.locator('.table .bar').first().boundingBox();
		const empty = await page.getByTestId('table-empty').boundingBox();
		const line = await page.getByText('Nobody matches that search.').boundingBox();
		note(`${tag} search empty: bar bottom=${(bar?.y ?? 0) + (bar?.height ?? 0)} empty top=${empty?.y} line top=${line?.y}`);
		await shot(page, `mgr-${tag}-search-empty`);
	});
}

test.describe('touch tablet', () => {
	test.use({ viewport: { width: 1024, height: 768 }, hasTouch: true, isMobile: true });
	test('the manager table on a touch tablet (8.7)', async ({ page }) => {
		await signInAs(page, f.lead.email);
		await go(page, '/sales/people');
		await expect(page.getByTestId('data-table')).toBeVisible();
		const hover = await page.evaluate(() => matchMedia('(hover: none)').matches);
		const tight = await page.locator('[role="columnheader"][data-tight]').count();
		const menus = await page.locator('[role="columnheader"] .menu-btn').evaluateAll((bs) => bs.map((b) => `${getComputedStyle(b).opacity}/${getComputedStyle(b).pointerEvents}`));
		note(`tablet hover:none=${hover} tight=${tight} menus=${menus.join(' ')}`);
		await shot(page, 'mgr-t-people');
	});
});

test('zz keep the artifact (fails on purpose)', async () => {
	note(`done ${istDay(0)}`);
	expect('keep the shots', 'temporary spec: fails so CI uploads test-results').toBe('');
});
