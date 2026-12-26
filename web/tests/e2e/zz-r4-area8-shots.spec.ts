/** TEMPORARY (round 4, area 8): screenshots of the fixed screens. Deleted before the final commit. */
import { expect, test, type Page } from '@playwright/test';
import { hydrated } from './nav';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 420_000 });

const DESKTOP = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };
const shot = (page: Page, name: string, fullPage = false) => page.screenshot({ path: `test-results/shots/a8-${name}.png`, fullPage });

test('schedule shots (ux world, Lead Artist)', async ({ page, context, request }) => {
	await localOnly(context);
	const world = await uxWorld(request);
	await signInAs(page, world.people.lead_artist.email);
	await page.setViewportSize(DESKTOP);
	await page.goto('/schedule');
	await hydrated(page);
	await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
	await page.waitForTimeout(800);
	await shot(page, 'sched-d');
	const tl = await page.locator('[data-timeline]').boundingBox();
	console.log('timeline y at 1366:', tl?.y);
	await page.getByTestId('tray-toggle').click();
	await page.waitForTimeout(300);
	await shot(page, 'sched-d-tray-open');
	const idle = page.getByTestId('idle-toggle');
	if (await idle.count()) {
		await idle.scrollIntoViewIfNeeded();
		await shot(page, 'sched-d-idle');
	}
	await page.emulateMedia({ forcedColors: 'active' });
	await page.getByTestId('tray-toggle').click();
	await page.waitForTimeout(300);
	await shot(page, 'sched-d-forced');
	await page.emulateMedia({ forcedColors: 'none' });

	await page.setViewportSize(PHONE);
	await page.goto('/schedule');
	await hydrated(page);
	await page.waitForTimeout(800);
	await shot(page, 'sched-m');
	await page.getByTestId('filters-toggle').click();
	await page.getByRole('checkbox', { name: 'Hide finished' }).check();
	await page.waitForTimeout(300);
	await shot(page, 'sched-m-filters');
	// Focus order: the view switch, then Filters.
	const order = await page.evaluate(() =>
		[...document.querySelectorAll('.controls button, .controls [role="combobox"], .controls input')]
			.filter((e) => (e as HTMLElement).offsetParent !== null)
			.map((e) => (e.textContent || (e as HTMLInputElement).type || '').trim().slice(0, 20))
	);
	console.log('phone controls DOM order:', JSON.stringify(order));
	await page.emulateMedia({ forcedColors: 'active' });
	await shot(page, 'sched-m-forced');
	await page.uncheck('input[type=checkbox]').catch(() => {});
});

test('qc guest room: top bar and image viewer', async ({ page, browser, request }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } })).ok()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	expect(mine.ok(), await mine.text()).toBeTruthy();
	const fx = (await mine.json()) as { artist_email: string; project: string; emails: Record<string, string>; fix: { version: string } };
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: fx.artist_email } })).status()).toBe(204);
	const shared = (await (await page.request.get(`/api/projects/${fx.project}/versions/${fx.fix.version}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${fx.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	expect(made.status(), await made.text()).toBe(201);
	const draft = ((await made.json()) as { id: string }).id;
	const file = await page.request.post('/api/test/media-fixture', { data: { project_id: fx.project, version_id: draft, fixture: 'image', slot_name: 'Still 07' } });
	expect(file.ok(), await file.text()).toBeTruthy();
	await page.goto(`/projects/${fx.project}/versions/${draft}`);
	await hydrated(page);
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as {
		user_id: string;
		name: string;
		on_project: boolean;
		freelancer: boolean;
	}[];
	const guest = list.find((c) => !c.on_project && !c.freelancer)!;
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await dialog.locator(`[data-person="${guest.user_id}"]`).click();
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${guest.name}`)).toBeVisible();

	const ctx = await browser.newContext({ baseURL: WEB, viewport: DESKTOP });
	const check = await ctx.newPage();
	expect((await check.request.post('/api/test/sign-in-as', { data: { email: fx.emails[guest.name] } })).status()).toBe(204);
	await check.goto(`/projects/${fx.project}/versions/${draft}`);
	await hydrated(check);
	await check.waitForTimeout(1500);
	await shot(check, 'room-d');
	await check.getByRole('button', { name: 'Actual size', exact: true }).click();
	await check.waitForTimeout(300);
	await shot(check, 'room-d-actual');
	await check.emulateMedia({ forcedColors: 'active' });
	await shot(check, 'room-d-forced');
	await check.emulateMedia({ forcedColors: 'none' });
	await check.setViewportSize(PHONE);
	await check.waitForTimeout(800);
	await shot(check, 'room-m');
	await ctx.close();
});

test('zz keep the artifact', () => {
	expect(true, 'fails on purpose so the shots are uploaded').toBe(false);
});
