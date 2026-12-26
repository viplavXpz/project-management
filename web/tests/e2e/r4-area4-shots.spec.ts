/**
 * TEMPORARY (round 4, area 4): screenshots of the fixed sales screens at 1366 x 768 and 390 x 844,
 * as a rep, a closer and the sales manager. Fails on purpose so the results are kept. Deleted
 * before the final commit.
 */
import { expect, test, type Page } from '@playwright/test';
import * as fs from 'node:fs';
import { localOnly, signInAs } from './sales-helpers';
import { uxWorld } from './ux-world';
import { WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });
test.setTimeout(420_000);

test.beforeEach(async ({ context }) => {
	await localOnly(context);
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement).closest('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

const notes: Record<string, unknown> = {};

async function shot(page: Page, name: string, full = false) {
	await page.waitForTimeout(500);
	await page.screenshot({ path: test.info().outputPath(`${name}.png`), fullPage: full });
}

async function measure(page: Page, name: string) {
	notes[name] = await page.evaluate(() => {
		const out: string[] = [];
		const sc = document.querySelector('[data-testid="data-table"] .scroller') as HTMLElement | null;
		if (sc) out.push(`table sideways ${sc.scrollWidth - sc.clientWidth}`);
		document.querySelectorAll('[data-testid="table-row"] .cell, .headrow [role=columnheader]').forEach((c) => {
			c.querySelectorAll('*').forEach((el) => {
				const e = el as HTMLElement;
				if (e.children.length === 0 && e.scrollWidth > e.clientWidth + 1) out.push(`cut ${(c as HTMLElement).dataset.col ?? ''} "${e.textContent?.trim()}" ${e.clientWidth}/${e.scrollWidth}`);
			});
		});
		const cols = [...document.querySelectorAll('.headrow [role=columnheader]')].map((h) => `${(h as HTMLElement).dataset.col}:${Math.round(h.getBoundingClientRect().width)}`);
		out.push('cols ' + cols.join(' '));
		out.push(`page sideways ${document.documentElement.scrollWidth - document.documentElement.clientWidth}`);
		const css = getComputedStyle(document.documentElement);
		out.push(`vars wrapup=${css.getPropertyValue('--wrapup-space')} needs=${css.getPropertyValue('--needs-email-space')}`);
		return out;
	});
}

async function boxes(page: Page, name: string, ids: string[]) {
	const out: Record<string, unknown> = {};
	for (const id of ids) {
		const l = page.getByTestId(id).first();
		out[id] = (await l.count()) ? await l.boundingBox() : null;
	}
	notes[name] = out;
}

async function scrollEnd(page: Page) {
	await page.evaluate(() => document.scrollingElement?.scrollTo(0, document.scrollingElement.scrollHeight));
}

function save() {
	fs.writeFileSync(test.info().outputPath('measures.json'), JSON.stringify(notes, null, 2));
}

test('manager', async ({ page, request }) => {
	const w = await uxWorld(request);
	await signInAs(page, w.people.sales_lead.email);
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	await shot(page, 'mgr-d-people');
	await measure(page, 'mgr-d-people');
	for (const col of ['job_title', 'status', 'owner']) {
		await page.locator(`.headrow [data-col="${col}"]`).hover();
		await page.waitForTimeout(200);
		await page.screenshot({ path: test.info().outputPath(`mgr-d-people-head-${col}.png`), clip: { x: 236, y: 150, width: 1130, height: 120 } });
	}
	await page.mouse.move(700, 740);
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await shot(page, 'mgr-d-people-bulk');
	await page.getByTestId('bulk-bar').screenshot({ path: test.info().outputPath('mgr-d-bulk-bar.png') });
	await page.getByTestId('bulk-clear').click();

	await page.goto('/sales/parked');
	await hydrated(page);
	await shot(page, 'mgr-d-parked');
	await page.goto('/settings/sales/whatsapp');
	await hydrated(page);
	await shot(page, 'mgr-d-set-whatsapp');
	await page.goto(`/companies/${w.detail.sales_company}`);
	await hydrated(page);
	await shot(page, 'mgr-d-company', true);
	await page.goto('/sales/today');
	await hydrated(page);
	await shot(page, 'mgr-d-today');
	await page.goto('/sales/team');
	await hydrated(page);
	await shot(page, 'mgr-d-team', true);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	await shot(page, 'mgr-d-set-day', true);

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/people');
	await hydrated(page);
	await page.getByTestId('phone-select').click();
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await shot(page, 'mgr-m-people-bulk');
	await boxes(page, 'mgr-m-people-bulk', ['bulk-bar', 'bottom-bar']);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	await shot(page, 'mgr-m-set-day-full', true);
	await page.goto('/sales/today');
	await hydrated(page);
	await shot(page, 'mgr-m-today');
	save();
	expect(false, 'shots taken (temporary spec)').toBe(true);
});

test('rep', async ({ page, request }) => {
	const w = await uxWorld(request);
	await noDialler(page);
	await signInAs(page, w.people.rep.email);
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto('/sales/numbers');
	await hydrated(page);
	await shot(page, 'rep-d-numbers-full', true);
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(page.getByTestId('table-row').first()).toBeVisible();
	await shot(page, 'rep-d-people');
	await measure(page, 'rep-d-people');
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await page.getByTestId('bulk-bar').screenshot({ path: test.info().outputPath('rep-d-bulk-bar.png') });
	const all = page.getByTestId('bulk-all');
	if (await all.count()) await all.screenshot({ path: test.info().outputPath('rep-d-bulk-all.png') });
	await page.getByTestId('bulk-clear').click();

	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/people');
	await hydrated(page);
	await shot(page, 'rep-m-people');
	await page.goto('/sales/numbers');
	await hydrated(page);
	await shot(page, 'rep-m-numbers-full', true);

	// A call from my phone, not logged yet: the banner follows to Leads.
	await page.goto(`/sales/people/${w.detail.sales_person}`);
	await hydrated(page);
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(page.getByTestId('wrapup-banner')).toBeVisible();
	await page.getByTestId('phone-select').click();
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	await shot(page, 'rep-m-people-bulk-banner');
	await boxes(page, 'rep-m-people-bulk-banner', ['bulk-bar', 'wrapup-banner', 'bottom-bar']);
	await measure(page, 'rep-m-people-bulk-banner-vars');
	await page.goto('/settings/email');
	await hydrated(page);
	await scrollEnd(page);
	await shot(page, 'rep-m-settings-email-end');
	await page.goto('/sales/numbers');
	await hydrated(page);
	await scrollEnd(page);
	await shot(page, 'rep-m-numbers-end');
	await page.goto('/sales/companies');
	await hydrated(page);
	await scrollEnd(page);
	await shot(page, 'rep-m-companies-end');
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto('/sales/people');
	await hydrated(page);
	await shot(page, 'rep-d-people-banner');
	await boxes(page, 'rep-d-people-banner', ['wrapup-banner', 'data-table']);
	save();
	expect(false, 'shots taken (temporary spec)').toBe(true);
});

test('closer', async ({ page, request }) => {
	const w = await uxWorld(request);
	await noDialler(page);
	// Rina is the closer; Ravi sets one of his leads to Discovery call done.
	await signInAs(page, w.people.sales_lead.email);
	const now = await page.request.get('/api/sales/settings/follow-ups');
	expect(now.ok(), await now.text()).toBeTruthy();
	const put = await page.request.put('/api/sales/settings/follow-ups', { data: { ...((await now.json()) as object), closer_id: w.people.rep_b.id } });
	expect(put.ok(), await put.text()).toBeTruthy();
	await signInAs(page, w.people.rep.email);
	const id = w.detail.sales_person;
	const dc = await page.request.post(`/api/sales/people/${id}/status`, { data: { code: 'DC' } });
	expect(dc.ok(), await dc.text()).toBeTruthy();
	await expect
		.poll(async () => ((await (await page.request.get(`/api/sales/people/${id}`)).json()) as { read_only?: boolean }).read_only, { timeout: 60_000 })
		.toBe(true);
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto(`/sales/booked/${id}`);
	await hydrated(page);
	await shot(page, 'rep-d-booked-lead');

	await signInAs(page, w.people.rep_b.email);
	await page.setViewportSize({ width: 1366, height: 768 });
	await page.goto('/sales/people');
	await hydrated(page);
	await shot(page, 'closer-d-people');
	await measure(page, 'closer-d-people');
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/sales/today');
	await hydrated(page);
	await shot(page, 'closer-m-today');
	await scrollEnd(page);
	await shot(page, 'closer-m-today-end');
	await boxes(page, 'closer-m-today-end', ['needs-email', 'bottom-bar']);
	await page.goto('/sales/people');
	await hydrated(page);
	await shot(page, 'closer-m-people');
	await page.goto(`/sales/people/${id}`);
	await hydrated(page);
	await shot(page, 'closer-m-lead');
	await scrollEnd(page);
	await shot(page, 'closer-m-lead-end');
	await boxes(page, 'closer-m-lead-end', ['needs-email', 'needs-email-pill']);
	// The phone sheet: "won't share" says Noted, with the focus on its Undo.
	await page.goto('/sales/today');
	await hydrated(page);
	const card = page.getByTestId('needs-email');
	await card.getByTestId('needs-email-pill').click();
	await card.getByTestId('needs-email-show').click();
	const sheet = page.getByRole('dialog');
	await sheet.getByTestId('needs-email-wont-share').first().click();
	await shot(page, 'closer-m-sheet-noted');
	notes['closer-m-sheet-focus'] = await page.evaluate(() => (document.activeElement as HTMLElement | null)?.dataset.testid ?? document.activeElement?.tagName);
	await sheet.getByTestId('needs-email-noted-undo').click();
	await shot(page, 'closer-m-sheet-undone');
	save();
	expect(false, 'shots taken (temporary spec)').toBe(true);
});
