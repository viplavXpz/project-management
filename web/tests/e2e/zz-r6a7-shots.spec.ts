// TEMPORARY (round 6, area 7): screenshots of the fixed screens. Deleted before the final commit.
import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 420_000 });

const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };
const dir = 'test-results/shots/r6a7';
const shot = (page: Page, name: string, fullPage = false) => page.screenshot({ path: `${dir}/${name}.png`, fullPage }).catch(() => {});
const hydrated = (page: Page) => page.locator('html[data-hydrated]').waitFor();
async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}
async function windowOf(browser: Browser, email: string, size = D) {
	const ctx = await browser.newContext({ baseURL: WEB, viewport: size });
	const page = await ctx.newPage();
	await signInAs(page, email);
	return { ctx, page };
}
async function step(name: string, fn: () => Promise<void>) {
	try {
		await fn();
	} catch (e) {
		console.log(`STEP FAILED ${name}: ${String(e).slice(0, 300)}`);
	}
}
async function both(page: Page, url: string, name: string, after?: () => Promise<void>) {
	for (const [tag, size] of [['d', D], ['m', M]] as const) {
		await page.setViewportSize(size);
		await page.goto(url);
		await hydrated(page);
		await page.waitForTimeout(1200);
		if (after) await after();
		await shot(page, `${name}-${tag}`);
		await shot(page, `${name}-${tag}-full`, true);
	}
}

test('ux world screens', async ({ page, request, browser }) => {
	const w = await uxWorld(request);
	const project = `/projects/${w.detail.project}`;
	await step('artist', async () => {
		await signInAs(page, w.people.artist.email);
		await both(page, project, 'artist-project');
		await both(page, `${project}/people`, 'artist-people');
		await both(page, '/schedule', 'artist-schedule');
	});
	await step('lead artist', async () => {
		await signInAs(page, w.people.lead_artist.email);
		await both(page, project, 'lead-project');
		await both(page, `${project}/people`, 'lead-people');
		await both(page, '/schedule', 'lead-schedule');
	});
	await step('client room', async () => {
		const c = await windowOf(browser, w.people.client.email);
		const { project_id, version_id } = w.detail.client_review_room;
		const v = (await (await c.page.request.get(`/api/projects/${project_id}/versions/${version_id}`)).json()) as { items: { id: string }[] };
		for (const body of ['Make the cap darker', 'Less glare on the label']) {
			const res = await c.page.request.post(`/api/projects/${project_id}/versions/${version_id}/comments`, {
				data: { item_id: v.items[0].id, body, anchor: { kind: 'point', x: 0.5, y: 0.5 } }
			});
			console.log('comment', res.status());
		}
		await both(c.page, `/projects/${project_id}/versions/${version_id}`, 'client-room');
		await c.ctx.close();
	});
	expect(false, 'shots only').toBe(true);
});

test('qc screens', async ({ page, request, browser }) => {
	expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
	expect((await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } })).ok()).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`, { data: { fixes: true } });
	const fx = (await mine.json()) as { artist_email: string; project: string; emails: Record<string, string>; fix: { version: string } };
	await page.setViewportSize(D);
	await signInAs(page, fx.artist_email);
	const shared = (await (await page.request.get(`/api/projects/${fx.project}/versions/${fx.fix.version}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${fx.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	const draft = ((await made.json()) as { id: string }).id;
	await page.request.post('/api/test/media-fixture', { data: { project_id: fx.project, version_id: draft, fixture: 'image', slot_name: 'Still 07' } });
	const room = `/projects/${fx.project}/versions/${draft}`;
	await both(page, room, 'draft-room');
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as {
		user_id: string;
		name: string;
		on_project: boolean;
	}[];
	const onProject = list.find((c) => c.on_project) ?? list[0];
	// The ask, on a phone: the dialog filled, then the toast over the state line.
	await page.setViewportSize(M);
	await page.goto(room);
	await hydrated(page);
	await page.waitForTimeout(1000);
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await expect(dialog).toBeVisible();
	await dialog.locator(`[data-person="${onProject.user_id}"]`).click();
	await dialog.getByLabel('What to look at, if you like').fill('The logo size in the last second, and whether the sky colour matches the approved still from round one');
	await page.waitForTimeout(400);
	await shot(page, 'qc-dialog-filled-m');
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${onProject.name}`).first()).toBeVisible();
	await page.waitForTimeout(300);
	await shot(page, 'sent-toast-m-early');
	await page.waitForTimeout(1500);
	await shot(page, 'sent-toast-m');

	const check = await windowOf(browser, fx.emails[onProject.name], M);
	await step('checker phone', async () => {
		await check.page.goto(room);
		await hydrated(check.page);
		await check.page.waitForTimeout(1200);
		await shot(check.page, 'checker-room-m');
		await check.page.getByTestId('qc-write').click();
		await check.page.waitForTimeout(600);
		await shot(check.page, 'checker-write-m');
		await check.page.setViewportSize(D);
		await check.page.waitForTimeout(600);
		await shot(check.page, 'checker-room-d');
	});
	await check.ctx.close();
	expect(false, 'shots only').toBe(true);
});
