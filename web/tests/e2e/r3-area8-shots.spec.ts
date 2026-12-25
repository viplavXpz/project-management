// TEMPORARY (round 3, area 8): screenshots of the fixed screens for a visual check. Deleted
// before the final commit. Fails at the end on purpose, so CI keeps test-results.
import { expect, test, type APIRequestContext, type Page, type TestInfo } from '@playwright/test';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB, actionTimeout: 15_000 });
test.describe.configure({ timeout: 300_000 });

const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };
let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

async function go(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
	await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
	await page.waitForTimeout(400);
}
async function shot(page: Page, info: TestInfo, name: string, full = false) {
	await page.screenshot({ path: info.outputPath(`${name}.png`), fullPage: full });
}
const from = () => {
	const [y, m, d] = world.today.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d - 3)).toISOString().slice(0, 10);
};

test('schedule', async ({ page }, info) => {
	await signInAs(page, world.people.lead_artist.email);
	for (const [w, vp] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(vp);
		await go(page, `/schedule?view=person&zoom=month&from=${from()}`);
		await shot(page, info, `schedule-${w}`);
		await shot(page, info, `schedule-${w}-full`, true);
		if (w === 'm') {
			await page.getByTestId('filters-toggle').click();
			await shot(page, info, 'schedule-m-filters');
			await page.getByTestId('filters-toggle').click();
		} else if (await page.getByTestId('idle-toggle').isVisible()) {
			await page.getByTestId('idle-toggle').click();
			await shot(page, info, 'schedule-d-idle-open');
		}
		await page.getByRole('group', { name: 'Rows' }).getByRole('button', { name: 'By project' }).click();
		await page.waitForTimeout(400);
		await shot(page, info, `schedule-${w}-project`);
		await go(page, `/schedule?view=person&zoom=month&from=${from()}`);
		const where = w === 'm' ? page.locator('[data-schedule-list]') : page.locator('[data-timeline]');
		const bar = where.getByRole('button', { name: /^Storyboard,/ }).first();
		await bar.focus();
		await page.keyboard.press('Enter');
		const dlg = page.getByRole('dialog', { name: /^Change: Storyboard/ });
		await expect(dlg).toBeVisible();
		await page.waitForTimeout(300);
		await shot(page, info, `change-${w}`);
		await dlg.getByRole('button', { name: 'Move the whole bar 1 day later' }).click();
		await shot(page, info, `change-${w}-moved`);
		await page.keyboard.press('Escape');
	}
});

test('home and projects', async ({ page }, info) => {
	await signInAs(page, world.people.admin.email);
	for (const [w, vp] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(vp);
		await go(page, '/');
		await shot(page, info, `home-${w}-full`, true);
		await go(page, '/projects');
		await shot(page, info, `projects-${w}`);
	}
	await page.setViewportSize(D);
	await go(page, '/projects');
	await page.getByRole('button', { name: 'Fold the sidebar' }).click();
	await page.waitForTimeout(400);
	await shot(page, info, 'projects-d-folded');
	await page.screenshot({ path: info.outputPath('rail-zoom.png'), clip: { x: 0, y: 80, width: 70, height: 600 } });
	await page.getByRole('button', { name: 'Open the sidebar' }).click();
	await page.emulateMedia({ forcedColors: 'active' });
	await go(page, '/projects');
	await shot(page, info, 'projects-d-forced');
	await signInAs(page, world.people.lead_artist.email);
	await go(page, `/schedule?view=person&zoom=month&from=${from()}`);
	await shot(page, info, 'schedule-d-forced');
	await page.emulateMedia({ forcedColors: 'none' });
});

test('client said', async ({ page }, info) => {
	await signInAs(page, world.people.admin.email);
	for (const [w, vp] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(vp);
		await go(page, `/projects/${world.detail.client_project}`);
		await page.locator('header').getByRole('button', { name: /^(Record the client's answer|Client said…)$/ }).first().click();
		const said = page.locator('[role="dialog"].said');
		await expect(said.getByText('What did they say?')).toBeVisible();
		await page.waitForTimeout(300);
		await shot(page, info, `said-${w}`);
		await said.getByLabel('Note for the record').focus();
		await page.waitForTimeout(300);
		await shot(page, info, `said-${w}-note`);
		await said.evaluate((el) => (el.scrollTop = el.scrollHeight));
		await page.waitForTimeout(300);
		await shot(page, info, `said-${w}-end`);
		await said.getByRole('button', { name: 'Cancel' }).click();
	}
	// The plan part of a confirmed plan (Lumen film) on a phone.
	await page.setViewportSize(M);
	await go(page, `/projects/${world.detail.project}`);
	await page.getByTestId('plan-order').scrollIntoViewIfNeeded().catch(() => {});
	await shot(page, info, 'plan-m');
});

test('pass on and my work', async ({ page }, info) => {
	const f = world.fixtures.my_work as unknown as { artist_email: string; fix: { comment: string } };
	await signInAs(page, f.artist_email);
	for (const [w, vp] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(vp);
		await go(page, '/my-work');
		const menu = page.locator(`[data-work-fix="${f.fix.comment}"]`).getByRole('button', { name: /^More for/ }).first();
		await menu.click();
		await page.getByRole('menuitem', { name: /^Pass on/ }).click();
		await expect(page.getByRole('dialog', { name: 'Pass on' })).toBeVisible();
		await page.waitForTimeout(300);
		await shot(page, info, `passon-${w}`);
		await page.keyboard.press('Escape');
	}
});

async function draft(request: APIRequestContext, page: Page): Promise<{ project: string; id: string }> {
	const f = world.fixtures.my_work as unknown as { project: string; artist_email: string; fix: { version: string } };
	await signInAs(page, f.artist_email);
	const shared = (await (await page.request.get(`/api/projects/${f.project}/versions/${f.fix.version}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${f.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	const id = ((await made.json()) as { id: string }).id;
	await page.request.post('/api/test/media-fixture', { data: { project_id: f.project, version_id: id, fixture: 'image', slot_name: 'Still 07' } });
	void request;
	return { project: f.project, id };
}

test('review rooms', async ({ page, request }, info) => {
	await page.setViewportSize(D);
	const d = await draft(request, page);
	await signInAs(page, world.people.lead_artist.email);
	await go(page, `/projects/${d.project}/versions/${d.id}`);
	await shot(page, info, 'room-draft-d');
	const r = world.fixtures.review as unknown as { project_id: string; version_id: string; lead: { email: string } };
	await signInAs(page, r.lead.email);
	await go(page, `/projects/${r.project_id}/versions/${r.version_id}`);
	await shot(page, info, 'room-lead-d');
	if (await page.getByTestId('give-all').isVisible()) {
		await page.getByTestId('give-all').click();
		await page.waitForTimeout(300);
		await shot(page, info, 'give-d');
		await page.keyboard.press('Escape');
	}
	await signInAs(page, world.people.client.email);
	for (const [w, vp] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(vp);
		await go(page, `/projects/${world.detail.client_review_room.project_id}/versions/${world.detail.client_review_room.version_id}`);
		await shot(page, info, `client-room-${w}`);
		await shot(page, info, `client-room-${w}-full`, true);
	}
});

test('freelancer help and settings', async ({ page }, info) => {
	await page.setViewportSize(M);
	await signInAs(page, world.people.freelancer.email);
	await go(page, '/projects');
	await shot(page, info, 'freelancer-projects-m', true);
	await signInAs(page, world.people.admin.email);
	await go(page, '/projects');
	await shot(page, info, 'admin-projects-m', true);
	await page.setViewportSize(D);
	await go(page, '/help');
	await shot(page, info, 'help-d', true);
	// The Save bar on a phone, after a save.
	await page.setViewportSize(M);
	await go(page, '/settings/calendar');
	const box = page.locator('input[type="checkbox"]:not(:checked)').first();
	await box.check();
	await shot(page, info, 'savebar-m-dirty');
	await page.getByTestId('save-bar-button').click();
	await page.waitForTimeout(1500);
	await shot(page, info, 'savebar-m-saved');
	await page.mouse.wheel(0, 300);
	await page.waitForTimeout(500);
	await shot(page, info, 'savebar-m-scrolled');
	// Sales chips (shared choice style).
	await page.setViewportSize(D);
	await signInAs(page, world.people.rep.email);
	await go(page, '/sales/inbox');
	await shot(page, info, 'inbox-d');
});

test('zz keep the artifact', () => {
	expect('kept', 'fails on purpose so CI uploads test-results').toBe('not kept');
});
