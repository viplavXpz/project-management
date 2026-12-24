// TEMPORARY (round-2 area 8 shots): deleted before the branch's last commit.
import { appendFileSync, mkdirSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { hydrated } from './nav';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 600_000 });

const D = { width: 1366, height: 768 };
const M = { width: 390, height: 844 };
const OUT = 'test-results/r2a8';
mkdirSync(OUT, { recursive: true });

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

function note(line: string) {
	appendFileSync(`${OUT}/notes.txt`, `${line}\n`);
}

async function go(page: Page, path: string) {
	const res = await page.goto(path);
	if ((res?.status() ?? 0) >= 400) note(`${path} answered ${res?.status()}`);
	await hydrated(page);
	await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
}

async function shot(page: Page, name: string, fullPage = true) {
	await page.waitForTimeout(400);
	await page.screenshot({ path: `${OUT}/${name}.png`, fullPage });
}

async function at(page: Page, size: { width: number; height: number }) {
	await page.setViewportSize(size);
}

const tag = (s: { width: number }) => (s.width > 500 ? 'd' : 'm');

async function focusName(page: Page): Promise<string> {
	return page.evaluate(() => {
		const a = document.activeElement as HTMLElement | null;
		if (!a || a === document.body) return 'BODY';
		return `${a.tagName.toLowerCase()}${a.getAttribute('data-testid') ? `[${a.getAttribute('data-testid')}]` : ''} "${(a.getAttribute('aria-label') ?? a.textContent ?? '').trim().slice(0, 60)}"`;
	});
}

async function fromMenu(page: Page, scope: Page | Locator, menu: string | RegExp, item: string | RegExp) {
	const button = scope.getByRole('button', { name: typeof menu === 'string' ? `More for ${menu}` : menu, exact: typeof menu === 'string' }).first();
	await button.click();
	await page.getByRole('menuitem', { name: item }).click();
}

async function homeAction(page: Page, kind: string, label: RegExp) {
	const needs = page.getByTestId('needs-you');
	const more = needs.getByRole('button', { name: /^Show \d+ more$/ });
	if (await more.isVisible()) await more.click();
	const row = needs.locator(`[data-testid="thing"][data-kind="${kind}"]`).first();
	const own = row.getByRole('button', { name: label }).or(row.getByRole('link', { name: label }));
	if ((await own.count()) > 0) {
		await own.first().click();
		return;
	}
	await fromMenu(page, row, /^More for /, label);
}

test.skip('studio pages: setup, sidebar, empty states, chips, roles, schedule, settings back, project', async ({ page }) => {
	const admin = world.people.admin.email;
	await signInAs(page, admin);
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, '/settings/setup');
		const fold = page.getByRole('button', { name: /^Done/ });
		note(`setup ${tag(s)}: header "${await page.getByTestId('page-meta').innerText().catch(() => '-')}", fold "${(await fold.innerText().catch(() => '-')).trim()}"`);
		await fold.click().catch(() => {});
		await shot(page, `01-setup-${tag(s)}`);
		await go(page, '/projects');
		await shot(page, `05-projects-chips-${tag(s)}`, false);
		await go(page, '/settings/roles');
		await shot(page, `07-roles-${tag(s)}`);
		await go(page, `/settings/roles/${world.detail.role}`);
		await shot(page, `09-role-${tag(s)}`, false);
		await go(page, `/settings/people/${world.detail.studio_person}/data`);
		await shot(page, `09-person-data-${tag(s)}`, false);
		await go(page, '/notifications');
		await shot(page, `04-notifications-${tag(s)}`, false);
		await go(page, `/projects/${world.detail.project}/files`);
		await shot(page, `04-project-files-${tag(s)}`);
		await go(page, `/companies/${world.detail.sales_company}`);
		await shot(page, `05-company-${tag(s)}`);
		await go(page, `/projects/${world.detail.project}`);
		await shot(page, `06-project-${tag(s)}`);
		await go(page, `/projects/${world.detail.project}/history`);
		await shot(page, `05-history-chips-${tag(s)}`, false);
	}
	// Schedule by project on a phone: no Unassigned group, each job names its person.
	await at(page, M);
	await go(page, '/schedule?view=project');
	const mode = page.getByTestId('mode-project');
	if (await mode.isVisible().catch(() => false)) await mode.click();
	await page.waitForTimeout(800);
	note(`schedule by project (m): unassigned link ${await page.getByTestId('to-unassigned').count()}, Unassigned region ${await page.locator('#list-unassigned').count()}`);
	await shot(page, '08-schedule-project-m');
	// Folded sidebar badge.
	await at(page, D);
	await go(page, '/');
	await page.getByRole('button', { name: 'Fold the sidebar' }).click();
	await page.waitForTimeout(400);
	await shot(page, '03-folded-sidebar-d', false);
	await page.screenshot({ path: `${OUT}/03-folded-rail-zoom-d.png`, clip: { x: 0, y: 0, width: 120, height: 400 } });
	await page.getByRole('button', { name: 'Open the sidebar' }).click();
	// Home (desktop and phone) as an unrelated user of EmptyState/List.
	await shot(page, '04-home-d');
	await at(page, M);
	await go(page, '/');
	await shot(page, '04-home-m');
});

test('empty states and my work for an artist with no work, and the freelancer', async ({ page }) => {
	for (const who of ['limited_artist', 'freelancer', 'lead_artist'] as const) {
		await signInAs(page, world.people[who].email);
		for (const s of [D, M]) {
			await at(page, s);
			await go(page, '/my-work');
			await shot(page, `04-my-work-${who}-${tag(s)}`, false);
			await go(page, '/notifications');
			await shot(page, `04-notifications-${who}-${tag(s)}`, false);
		}
	}
	// The bell's popover with nothing in it (desktop).
	await signInAs(page, world.people.limited_artist.email);
	await at(page, D);
	await go(page, '/my-work');
	await page.getByRole('button', { name: /^Notifications/ }).first().click().catch(() => {});
	await shot(page, '04-bell-popover-d', false);
});

test.skip('client: project, date answer, files, review room with no preview', async ({ page }) => {
	await signInAs(page, world.people.client.email);
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, `/projects/${world.detail.client_project}`);
		await shot(page, `11-client-project-${tag(s)}`);
		await go(page, `/projects/${world.detail.client_project}/files`);
		await shot(page, `04-client-files-${tag(s)}`, false);
		const r = world.detail.client_review_room;
		await go(page, `/projects/${r.project_id}/versions/${r.version_id}`);
		await shot(page, `12-client-room-${tag(s)}`, false);
		note(`client room ${tag(s)}: stage ${JSON.stringify(await page.locator('.stage-area').boundingBox())}, ask ${await page.getByTestId('no-preview-ask').count()}`);
	}
	// The studio's view of a room (an unrelated user of the general comment button and Dialog).
	await signInAs(page, world.people.admin.email);
	for (const s of [D, M]) {
		await at(page, s);
		const r = world.detail.review_room;
		await go(page, `/projects/${r.project_id}/versions/${r.version_id}`);
		await shot(page, `05-studio-room-${tag(s)}`, false);
	}
});

test.skip('sign in with a team address, and the root error page', async ({ page }) => {
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, '/sign-in');
		await page.getByRole('textbox', { name: /Email or WhatsApp/ }).fill('lena@xperie.nz');
		await page.waitForTimeout(300);
		await shot(page, `13-sign-in-team-${tag(s)}`, false);
	}
	await signInAs(page, world.people.admin.email);
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, '/');
		await page.route('**/__data.json*', (route) => route.fulfill({ status: 500, body: 'boom' }));
		if (s === D) await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: /^Schedule\b/ }).click();
		else await page.locator('nav').getByRole('link', { name: /^Projects\b/ }).last().click();
		await page.waitForTimeout(1500);
		note(`error ${tag(s)}: h1 "${await page.locator('h1').first().innerText().catch(() => '-')}", main nav ${await page.getByRole('navigation', { name: 'Main', exact: true }).count()}`);
		await shot(page, `10-error-${tag(s)}`, false);
		await page.unroute('**/__data.json*');
	}
});

test('dialogs: assign and note focus, give comments, pass on, share, clash, rep day, status edit', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	await at(page, D);
	// 8.14: focus after Escape.
	await go(page, '/');
	await homeAction(page, 'unassigned_feedback', /^Assign \d+ comment/);
	await expect(page.getByRole('dialog')).toBeVisible();
	await shot(page, '14-assign-d', false);
	await page.keyboard.press('Escape');
	await page.waitForTimeout(500);
	note(`assign: focus after Escape ${await focusName(page)}`);
	await go(page, '/');
	await homeAction(page, 'late_work', /^Write the reason/);
	await expect(page.getByRole('dialog')).toBeVisible();
	await page.keyboard.press('Escape');
	await page.waitForTimeout(500);
	note(`why late: focus after Escape ${await focusName(page)}`);

	// 8.15 give comments (the review fixture's Lead).
	const rev = world.fixtures.review as unknown as { project_id: string; version_id: string; lead: { email: string } };
	await signInAs(page, rev.lead.email);
	await go(page, `/projects/${rev.project_id}/versions/${rev.version_id}`);
	await page.getByTestId('give-all').click();
	const give = page.getByRole('dialog', { name: 'Give the comments to' });
	await expect(give).toBeVisible();
	await shot(page, '15-give-before-d', false);
	const combo = give.getByRole('combobox').first();
	await combo.click();
	await combo.pressSequentially('a');
	const opts = page.getByRole('option');
	await opts.first().waitFor({ timeout: 5000 }).catch(() => {});
	note(`give options: ${(await opts.allInnerTexts()).join(' | ')}`);
	const n = await opts.count();
	if (n > 0) await opts.nth(n - 1).click();
	await page.waitForTimeout(300);
	note(`give: dialog still open ${await give.isVisible()}, main "${await give.getByTestId('give-confirm').innerText().catch(() => '-')}"`);
	await shot(page, '15-give-picked-d', false);
	await page.keyboard.press('Escape');

	// 8.16 pass on (Meera, My work).
	const mw = world.fixtures.my_work as unknown as { artist_email: string; fix: { comment: string } };
	await signInAs(page, mw.artist_email);
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, '/my-work');
		await fromMenu(page, page.locator(`[data-work-fix="${mw.fix.comment}"]`), /^More for/, /^Pass on/);
		await expect(page.getByRole('dialog', { name: 'Pass on' })).toBeVisible();
		await page.waitForTimeout(800);
		note(`pass on ${tag(s)}: focus ${await focusName(page)}, people marks ${await page.locator('.people').evaluate((e) => [...e.attributes].map((a) => a.name).filter((n) => n.startsWith('data-more')).join(',')).catch(() => '-')}`);
		await shot(page, `16-pass-on-${tag(s)}`, false);
		await page.keyboard.press('Escape');
	}

	// 8.20 clash picker (Lead Artist, schedule by person).
	await signInAs(page, world.people.lead_artist.email);
	await at(page, D);
	await go(page, '/schedule?view=person');
	const clash = page.getByTestId('clash-row').first().getByRole('button', { name: /^Reassign/ }).first();
	if (await clash.isVisible().catch(() => false)) {
		await clash.click();
		await page.waitForTimeout(500);
		await shot(page, '20-clash-d', false);
		await page.getByTestId('give-job').first().click();
		await page.waitForTimeout(300);
		note(`clash: after Give with nobody: ${await page.getByRole('dialog').getByRole('alert').innerText().catch(() => '-')}`);
		await pickOption(page.getByRole('dialog').getByRole('combobox', { name: /^Give / }).first(), /\S/);
		await shot(page, '20-clash-picked-d', false);
		await page.keyboard.press('Escape');
	} else note('clash: no clash row');

	// 8.18 / 8.19 sales settings dialogs.
	await signInAs(page, world.people.sales_lead.email);
	await at(page, D);
	await go(page, '/settings/sales/team');
	await fromMenu(page, page.getByTestId('team-settings'), 'Ravi Rep', 'Change their day…');
	await page.waitForTimeout(500);
	await shot(page, '18-rep-day-d', false);
	await page.keyboard.press('Escape');
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, '/settings/sales/statuses');
		await fromMenu(page, page, 'Not contactable', 'Edit…');
		await page.waitForTimeout(500);
		await shot(page, `19-status-edit-${tag(s)}`, false);
		await page.keyboard.press('Escape');
	}
	// An unrelated settings form outside a dialog (ui-form keeps 32rem).
	await go(page, '/settings/sales/day');
	await shot(page, '18-sales-day-page-d', false);
});

test.skip('share with client (nobody can sign in)', async ({ page }) => {
	const mw = world.fixtures.my_work as unknown as { project: string; artist_email: string; fix: { version: string } };
	await signInAs(page, mw.artist_email);
	const shared = (await (await page.request.get(`/api/projects/${mw.project}/versions/${mw.fix.version}`)).json()) as { milestone_id: string };
	const made = await page.request.post(`/api/projects/${mw.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	const draft = ((await made.json()) as { id: string }).id;
	await page.request.post('/api/test/media-fixture', { data: { project_id: mw.project, version_id: draft, fixture: 'image', slot_name: 'Still 07' } });
	await signInAs(page, world.people.lead_artist.email);
	for (const s of [D, M]) {
		await at(page, s);
		await go(page, `/projects/${mw.project}/versions?open=${draft}`);
		await page.getByTestId('share-button').click();
		await page.waitForTimeout(1200);
		note(`share ${tag(s)}: deadline ${await page.getByTestId('share-deadline').count()}, nobody ${await page.getByTestId('share-nobody').count()}`);
		await shot(page, `17-share-${tag(s)}`, false);
		await page.keyboard.press('Escape');
	}
});

test('zz: fail on purpose so the shots are kept', async () => {
	expect('shots taken', 'temporary spec: fails on purpose to upload the results').toBe('fail');
});
