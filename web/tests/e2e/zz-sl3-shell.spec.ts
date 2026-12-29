/** TEMPORARY (29 Dec): the sidebar at the small-laptop sizes. Fails on purpose at the end so the
 *  shots upload. Deleted before the branch is done. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });

const SIZES = [
	[1093, 615],
	[1280, 720],
	[1366, 768],
	[1536, 864]
];

const hydrated = (page: Page) => page.locator('html[data-hydrated]').waitFor();

for (const who of ['rep', 'sales_lead', 'admin_takes_leads'] as const) {
	test(`zz shots: the sidebar, ${who}`, async ({ page, context, request }, info) => {
		test.setTimeout(400_000);
		await localOnly(context);
		const world = await uxWorld(request);
		await page.addInitScript(() => {
			document.addEventListener('click', (e) => {
				if ((e.target as HTMLElement).closest('a[href^="tel:"]')) e.preventDefault();
			});
		});
		// Both pills: two leads with no email, and (for someone with leads) a call not logged.
		await page.route('**/api/sales/me/needs-email', (r) =>
			r.fulfill({ json: { total: 2, people: [1, 2].map((n) => ({ id: `00000000-0000-0000-0000-00000000000${n}`, name: `Test Lead ${n}`, company_name: 'Test Co', status: 'CB', status_label: 'Call back' })) } })
		);
		await signInAs(page, world.people[who].email);
		await page.setViewportSize({ width: 1366, height: 768 });
		let lead = who === 'rep' ? `/sales/people/${world.detail.sales_person}` : null;
		if (who === 'admin_takes_leads') {
			await page.goto(`/sales/companies/${world.detail.sales_company}`);
			await hydrated(page);
			lead = await page.locator('a[href^="/sales/people/"]').first().getAttribute('href').catch(() => null);
		}
		if (lead) {
			await page.goto(lead);
			await hydrated(page);
			const call = page.getByTestId('call-main');
			if (await call.isEnabled().catch(() => false)) {
				await call.click();
				await page.waitForTimeout(1500);
			}
		}
		const log: string[] = [];
		for (const [width, height] of SIZES) {
			await page.setViewportSize({ width, height });
			for (const state of ['auto', 'other']) {
				await page.goto('/sales/companies');
				await hydrated(page);
				if (state === 'other') await page.getByTestId('sidebar-fold').click();
				await page.waitForTimeout(1200);
				const m = await page.evaluate(() => {
					const side = document.querySelector('aside[data-sidebar]') as HTMLElement;
					const nav = side.querySelector('nav') as HTMLElement;
					const cross = (a: DOMRect, b: DOMRect) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
					const covered = [...side.querySelectorAll('.rail-count')].filter((c) => cross(c.getBoundingClientRect(), c.closest('a')!.querySelector('svg')!.getBoundingClientRect())).length;
					return {
						folded: side.dataset.folded,
						menuOver: nav.scrollHeight - nav.clientHeight,
						sideOver: side.scrollHeight - side.clientHeight,
						pills: side.querySelectorAll('[data-testid="needs-email-pill"],[data-testid="wrapup-banner"]').length,
						ask: !!side.querySelector('[data-testid*="ask"]'),
						covered
					};
				});
				const tag = `${who} ${width}x${height} ${m.folded === 'true' ? 'rail' : 'open'}`;
				log.push(`${tag} ${JSON.stringify(m)}`);
				expect.soft(m.covered, `${tag}: a count over an icon`).toBe(0);
				if (height >= 720) expect.soft(Math.max(m.menuOver, m.sideOver), `${tag}: the menu scrolls`).toBeLessThanOrEqual(0);
				await page.screenshot({ path: info.outputPath(`${who}-${m.folded === 'true' ? 'rail' : 'open'}__${width}x${height}.png`) });
				// The person's fold is kept in the browser: put it back.
				if (state === 'other') await page.getByTestId('sidebar-fold').click();
			}
			// A long page scrolled to its end: the sidebar stays put.
			for (const path of ['/sales/inbox', '/sales/numbers', '/sales/companies', '/settings/email', ...(lead ? [lead] : [])]) {
				await page.goto(path);
				await hydrated(page);
				await page.waitForTimeout(900);
				const r = await page.evaluate(() => {
					window.scrollTo(0, 1e6);
					const side = document.querySelector('aside[data-sidebar]') as HTMLElement;
					const shell = document.querySelector('[data-shell="sidebar"].app') as HTMLElement;
					const end = shell.getBoundingClientRect().bottom;
					const past = [...document.querySelectorAll('body *')]
						.filter((e) => e.getBoundingClientRect().bottom > end + 1 && getComputedStyle(e).position !== 'fixed')
						.slice(0, 5)
						.map((e) => `${e.tagName}.${e.className}[${e.getAttribute('data-testid')}] ${Math.round(e.getBoundingClientRect().bottom - end)}`);
					return { y: window.scrollY, sideTop: Math.round(side.getBoundingClientRect().top), extra: document.documentElement.scrollHeight - Math.round(end + window.scrollY), past };
				});
				if (r.y > 0) log.push(`${who} ${width}x${height} ${path} ${JSON.stringify(r)}`);
				expect.soft(r.sideTop, `${who} ${width}x${height} ${path}: the sidebar moved`).toBe(0);
			}
		}
		console.log(log.join('\n'));
		expect(false, 'uploads the shots').toBe(true);
	});
}
