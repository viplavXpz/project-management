// TEMPORARY (round 5, area 7): screenshots of the fixed screens. Deleted before the final commit.
import { expect, test, type Browser, type Page } from '@playwright/test';
import { localOnly } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 420_000 });

const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };
const dir = 'test-results/shots/r5a7';
const shot = (page: Page, name: string) => page.screenshot({ path: `${dir}/${name}.png` }).catch(() => {});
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
	await page.goto(room);
	await hydrated(page);
	await page.waitForTimeout(1200);
	await shot(page, 'qcask-d-draft-room');
	await page.setViewportSize(M);
	await page.waitForTimeout(500);
	await shot(page, 'qcask-m-draft-room');
	await page.setViewportSize(D);
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as {
		user_id: string;
		name: string;
		on_project: boolean;
		freelancer: boolean;
	}[];
	const onProject = list.find((c) => c.on_project)!;
	await page.getByTestId('ask-qc').click();
	const dialog = page.getByRole('dialog', { name: 'Send for QC' });
	await expect(dialog).toBeVisible();
	await page.waitForTimeout(500);
	await shot(page, 'qcask-d-qc-dialog');
	await dialog.locator(`[data-person="${onProject.user_id}"]`).click();
	await dialog.getByLabel('What to look at, if you like').fill('The logo size in the last second, and the colour of the sky');
	await dialog.getByTestId('qc-submit').click();
	await expect(page.getByText(`Sent to ${onProject.name}`)).toBeVisible();
	await page.waitForTimeout(800);
	await shot(page, 'qcask-d-draft-room-asked');

	// The checker, at 1366 and 390.
	const check = await windowOf(browser, fx.emails[onProject.name]);
	await step('checker desktop', async () => {
		await check.page.goto(`/projects/${fx.project}`);
		await hydrated(check.page);
		await check.page.waitForTimeout(1500);
		await shot(check.page, 'checker-d-project-now');
		await check.page.goto(room);
		await hydrated(check.page);
		await check.page.waitForTimeout(1200);
		await shot(check.page, 'checker-d-room');
		await check.page.getByTestId('qc-needs').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'checker-d-needs-work-empty');
	});
	await step('checker phone', async () => {
		await check.page.setViewportSize(M);
		await check.page.goto(`/projects/${fx.project}`);
		await hydrated(check.page);
		await check.page.waitForTimeout(1500);
		await shot(check.page, 'checker-m-project-now');
		await check.page.goto(room);
		await hydrated(check.page);
		await check.page.waitForTimeout(1200);
		await shot(check.page, 'checker-m-room');
		await check.page.getByTestId('qc-write').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'checker-m-write-open');
		await check.page.getByTestId('qc-needs').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'checker-m-needs-work-empty');
		await check.page.locator('aside.right').evaluate((el) => (el.scrollTop = el.scrollHeight));
		await check.page.waitForTimeout(300);
		await shot(check.page, 'checker-m-needs-work-scrolled');
	});
	await check.ctx.close();
	await step('asker phone', async () => {
		await page.setViewportSize(M);
		await page.reload();
		await hydrated(page);
		await page.waitForTimeout(1000);
		await shot(page, 'qcask-m-draft-room-asked');
	});
	expect(false, 'shots only').toBe(true);
});

test('qc guest screens', async ({ page, request, browser }) => {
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
	const list = (await (await page.request.get(`/api/projects/${fx.project}/colleagues?for=qc&version=${draft}`)).json()) as {
		user_id: string;
		name: string;
		on_project: boolean;
		freelancer: boolean;
	}[];
	const guest = list.find((c) => !c.on_project && !c.freelancer)!;
	const asked = await page.request.post(`/api/projects/${fx.project}/versions/${draft}/qc`, { data: { checker: guest.user_id, look_at: 'The logo size' } });
	expect(asked.ok(), await asked.text()).toBeTruthy();
	const check = await windowOf(browser, fx.emails[guest.name]);
	await step('guest desktop', async () => {
		await check.page.goto(room);
		await hydrated(check.page);
		await check.page.waitForTimeout(1200);
		await shot(check.page, 'qcguest-d-room');
		await check.page.getByTestId('qc-needs').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'qcguest-d-needs-work-empty');
	});
	await step('guest phone', async () => {
		await check.page.setViewportSize(M);
		await check.page.goto(room);
		await hydrated(check.page);
		await check.page.waitForTimeout(1200);
		await shot(check.page, 'qcguest-m-room');
		await check.page.getByTestId('qc-write').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'qcguest-m-write-open');
		await check.page.getByTestId('qc-needs').click();
		await check.page.waitForTimeout(500);
		await shot(check.page, 'qcguest-m-needs-work-empty');
		const dbg = await check.page.evaluate(() => {
			const info = (sel: string) => {
				const el = document.querySelector<HTMLElement>(sel);
				if (!el) return `${sel}: none`;
				const r = el.getBoundingClientRect();
				const s = getComputedStyle(el);
				return `${sel}: top ${Math.round(r.top)} h ${Math.round(r.height)} sh ${el.scrollHeight} ch ${el.clientHeight} st ${el.scrollTop} ov ${s.overflowY} flex ${s.flex} minh ${s.minHeight} disp ${s.display} pos ${s.position}`;
			};
			return ['main#main', '.room', 'aside.right', '[data-comments-scroll]', '[data-testid="qc-bar"]', '[data-testid="qc-actions"]', 'aside.right > .space', '.left'].map(info).join('\n');
		});
		console.log('DEBUG\n' + dbg);
		await check.page.locator('aside.right').evaluate((el) => el.scrollBy(0, 500));
		await check.page.waitForTimeout(300);
		console.log('DEBUG after scroll ' + (await check.page.locator('aside.right').evaluate((el) => el.scrollTop)));
		await shot(check.page, 'qcguest-m-needs-work-scrolled');
	});
	await check.ctx.close();
	expect(false, 'shots only').toBe(true);
});

test('studio world screens', async ({ page, request, context }) => {
	await localOnly(context);
	const world = await uxWorld(request);
	await page.setViewportSize(D);
	// The Admin's review room (watermark) and the Lead's (Pass on).
	await step('admin review room', async () => {
		await signInAs(page, world.people.admin.email);
		await page.goto(`/projects/${world.detail.review_room.project_id}/versions/${world.detail.review_room.version_id}`);
		await hydrated(page);
		await page.waitForTimeout(2000);
		await shot(page, 'admin-d-review-room');
		await page.setViewportSize(M);
		await page.waitForTimeout(800);
		await shot(page, 'admin-m-review-room');
		await page.setViewportSize(D);
	});
	await step('admin schedule', async () => {
		await page.goto('/schedule');
		await hydrated(page);
		await page.waitForTimeout(1500);
		await shot(page, 'admin-d-schedule');
		await page.mouse.wheel(0, 2000);
		await page.waitForTimeout(500);
		await shot(page, 'admin-d-schedule-bottom');
	});
	await step('lead review room', async () => {
		await signInAs(page, world.people.lead_artist.email);
		await page.goto(`/projects/${world.detail.project}`);
		await hydrated(page);
		await page.waitForTimeout(1000);
		const versions = (await (await page.request.get(`/api/projects/${world.detail.project}/versions`)).json()) as { id: string }[] | { versions: { id: string }[] };
		const arr = Array.isArray(versions) ? versions : versions.versions;
		console.log('versions', JSON.stringify(arr).slice(0, 400));
		for (const [i, v] of arr.slice(0, 3).entries()) {
			await page.goto(`/projects/${world.detail.project}/versions/${v.id}`);
			await hydrated(page);
			await page.waitForTimeout(1500);
			await shot(page, `lead-d-review-room-${i}`);
		}
	});
	await step('lead milestone panel', async () => {
		const ms = (await (await page.request.get(`/api/projects/${world.detail.project}/milestones`)).json()) as { id: string; name: string }[];
		const m = ms[0];
		await page.setViewportSize(M);
		await page.goto(`/projects/${world.detail.project}?open=${m.id}`);
		await hydrated(page);
		await page.waitForTimeout(1500);
		await shot(page, 'lead-m-milestone-panel');
		await page.locator('.ui-side').first().evaluate((el) => el.querySelectorAll('*').forEach((c) => c instanceof HTMLElement && c.scrollHeight > c.clientHeight && (c.scrollTop = c.scrollHeight)));
		await page.waitForTimeout(400);
		await shot(page, 'lead-m-milestone-panel-bottom');
		await page.setViewportSize(D);
		await page.goto(`/projects/${world.detail.project}?open=${m.id}`);
		await hydrated(page);
		await page.waitForTimeout(1500);
		await shot(page, 'lead-d-milestone-panel');
	});
	await step('manager table', async () => {
		await signInAs(page, world.people.sales_lead.email);
		await page.setViewportSize(D);
		await page.goto('/sales/people');
		await hydrated(page);
		await page.waitForTimeout(2000);
		const heads = page.locator('[role="columnheader"][data-tight]');
		console.log('tight heads', await heads.count());
		if ((await heads.count()) > 0) {
			await heads.first().hover();
			await page.waitForTimeout(300);
		}
		await shot(page, 'manager-d-people-tight-hover');
		await page.getByRole('button', { name: /^Filter|Add filter/ }).first().click();
		await page.waitForTimeout(500);
		await shot(page, 'manager-d-people-filter');
	});
	await step('rep phone filter', async () => {
		await signInAs(page, world.people.rep.email);
		await page.setViewportSize(M);
		await page.goto('/sales/people');
		await hydrated(page);
		await page.waitForTimeout(1500);
		await shot(page, 'rep-m-people');
	});
	expect(false, 'shots only').toBe(true);
});
