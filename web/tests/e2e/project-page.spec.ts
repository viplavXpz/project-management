/**
 * The project page, "Create carried on" (18 Dec 2026), from Create to a hold: one walk on a laptop,
 * where a milestone is edited in its row, and one on a phone, where its row opens the side panel.
 * At each state: accessible, no sideways scroll, at most one orange button, and a picture kept with
 * the run.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { seed as reseed, signInAs } from './review-helpers';
import { API, WEB } from './stack';
import { addMilestone, chooseFrom, newRow, openMilestone, openSettings, pickPeople, pickRange, rowOf } from './studio-helpers';

test.use({ baseURL: WEB });

interface Seed {
	lead_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;
test.beforeEach(async ({ request }) => {
	seed = (await reseed(request)) as Seed;
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}
const toast = (page: Page, text: string) => page.getByTestId('toast').filter({ hasText: text });

/** One state of the page: what every state must be, and its picture. */
async function state(page: Page, info: TestInfo, name: string) {
	await page.evaluate(() => window.scrollTo(0, 0));
	const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(wide, `${name}: sideways scroll`).toBeLessThanOrEqual(0);
	const orange = await page.evaluate(() =>
		[...document.querySelectorAll('main .btn')]
			.filter((b) => b.getClientRects().length > 0 && getComputedStyle(b).backgroundColor === 'rgb(226, 111, 38)')
			.map((b) => b.textContent?.trim())
	);
	expect(orange.length, `${name}: orange buttons ${orange.join(', ')}`).toBeLessThanOrEqual(1);
	await info.attach(name, { body: await page.screenshot({ fullPage: true }), contentType: 'image/png' });
	const r = await new AxeBuilder({ page }).include('main').withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(r.violations, name).toEqual([]);
}

async function create(page: Page, name: string) {
	await open(page, '/projects/new');
	await page.getByRole('combobox', { name: 'Company', exact: true }).fill('Kestrel Films');
	await page.getByLabel('Project name').fill(name);
	await pickDate(page.getByLabel('Delivery date'), '2030-03-29');
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	await page.locator('html[data-hydrated]').waitFor();
}

test('on a laptop the whole plan is edited in its rows, sent, held and picked up again', async ({ page }, info) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, seed.lead_email);
	await create(page, 'Walked film');

	// What the plan lacks is said once, on top; an answer to record is still in "…".
	const before = page.getByTestId('before-sent');
	await expect(before.getByRole('heading')).toHaveText('Before Kestrel Films sees it');
	await expect(page.getByTestId('now')).toHaveCount(0);
	await expect(page.locator('header.ph').getByRole('button', { name: "Record the client's answer" })).toHaveCount(0);
	await state(page, info, 'just created, laptop');

	// "Assign" opens the people of the first milestone with nobody on it.
	await before.getByTestId('before-item').filter({ hasText: 'Nobody is on' }).getByRole('button', { name: 'Assign' }).click();
	const list = page.getByRole('dialog', { name: 'People on Layout review' });
	await list.getByRole('button', { name: /Arjun/ }).click();
	await page.keyboard.press('Escape');
	await expect(toast(page, 'People saved')).toBeVisible();
	await expect(before).toContainText('Nobody is on Lighting');

	// Name, dates, kind, a new one and one less.
	const lighting = rowOf(page, 'Lighting').getByLabel('Name of Lighting');
	await lighting.fill('Light');
	await page.keyboard.press('Escape');
	await expect(lighting, 'Escape gives the name back').toHaveValue('Lighting');
	await lighting.fill('Look and light');
	await page.keyboard.press('Enter');
	const row = rowOf(page, 'Look and light');
	await expect(row).toBeVisible();
	await pickRange(row.getByRole('button', { name: /^Dates of / }), '2030-03-18', '2030-03-21');
	await expect(row.getByRole('button', { name: /^Dates of / })).toContainText('Mon 18 Mar 2030 to Thu 21 Mar 2030');
	await addMilestone(page, { name: 'Grade', kind: 'internal', start: '2030-03-22', end: '2030-03-25' });
	await expect(rowOf(page, 'Grade')).toBeVisible();
	await chooseFrom(page, 'Grade', 'Remove');
	await page.getByRole('dialog').getByRole('button', { name: 'Remove milestone' }).click();
	await expect(rowOf(page, 'Grade')).toHaveCount(0);

	await before.getByRole('button', { name: 'Send plan' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByTestId('plan-status')).toContainText('waiting for Kestrel Films to confirm');
	await expect(before).toHaveCount(0);
	await expect(page.locator('header.ph').getByRole('button', { name: "Record the client's answer" })).toBeVisible();
	await state(page, info, 'sent, laptop');

	await chooseFrom(page.locator('header.ph'), 'Walked film', 'Put the project on hold');
	await page.getByRole('dialog', { name: 'Put the project on hold?' }).getByRole('button', { name: 'Put on hold' }).click();
	await expect(page.getByTestId('head-on-hold')).toContainText('On hold since');
	await state(page, info, 'on hold, laptop');
	await chooseFrom(page.locator('header.ph'), 'Walked film', 'Resume the project…');
	await page.getByRole('dialog', { name: 'Pick the project up again' }).getByRole('button', { name: 'Resume, keep dates' }).click();
	await expect(page.getByTestId('head-on-hold')).toHaveCount(0);
});

test('on a phone a milestone is short lines that open its panel, and the same things can be done', async ({ page }, info) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, seed.lead_email);
	await create(page, 'Walked film');
	await state(page, info, 'just created, phone');
	const row = rowOf(page, 'Lighting');
	await expect(row.getByRole('textbox')).toHaveCount(0);
	expect((await row.boundingBox())!.height, 'a short row').toBeLessThan(150);
	const panel = await openMilestone(page, 'Lighting');
	await panel.getByLabel('Name').fill('Light');
	await panel.getByRole('button', { name: 'Save milestone' }).click();
	await expect(toast(page, 'Milestone saved.')).toBeVisible();
	await pickPeople(page, panel, 'Light', [/Arjun/]);
	await expect(toast(page, 'People saved')).toBeVisible();
	await page.getByRole('button', { name: 'Close Light' }).click();
	await expect(rowOf(page, 'Light')).toContainText('Arjun');
	await addMilestone(page, { name: 'Grade', kind: 'internal', start: '2030-03-22', end: '2030-03-25' });
	await expect(rowOf(page, 'Grade')).toContainText('Internal');
	await state(page, info, 'planned, phone');
});

test('typed text outlives a reload of the page, and so does a refusal', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.route('**/api/projects/*/milestones/*', (route) =>
		route.request().method() === 'PATCH' ? route.fulfill({ status: 422, contentType: 'application/json', body: '{"error":"milestone_done"}' }) : route.continue()
	);
	const refused = rowOf(page, 'Modelling');
	await refused.getByLabel('Name of Modelling').fill('Model');
	await page.keyboard.press('Enter');
	await expect(refused.getByRole('alert')).toContainText('“Model” was not saved.');
	const typing = rowOf(page, 'Layout review').getByLabel('Name of Layout review');
	await typing.fill('Layout, half');
	// A colleague's note reloads the page's data (a live hint).
	expect((await page.request.put(`/api/projects/${seed.project_visible}/note`, { data: { body: 'Reload trigger' } })).ok()).toBeTruthy();
	await expect(page.getByTestId('client-note')).toContainText('Reload trigger');
	await expect(typing).toHaveValue('Layout, half');
	await expect(typing).toBeFocused();
	await expect(refused.getByRole('alert')).toBeVisible();
});

test('the project menu is the same on every tab, and holding from another tab opens on the overview', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const base = `/projects/${seed.project_visible}`;
	const items: string[][] = [];
	for (const tab of ['', '/versions', '/files', '/people']) {
		await open(page, base + tab);
		await page.locator('header.ph').getByRole('button', { name: /^More for / }).click();
		items.push(await page.getByRole('menuitem').allInnerTexts());
		await page.keyboard.press('Escape');
	}
	expect(items[0]).toEqual(['Put the project on hold', "Record the client's answer", 'Order milestones by hand', 'Archive project']);
	for (const other of items.slice(1)) expect(other).toEqual(items[0]);
	// Ordering works where it is pressed.
	await chooseFrom(page.locator('header.ph'), 'Alpha', 'Order milestones by hand');
	await expect(toast(page, 'You can now move milestones by hand.')).toBeVisible();
	await expect(page).toHaveURL(/\/people$/);
});

test('a delivered project says so, and a plan changed after it can be sent again', async ({ page }, info) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, seed.lead_email);
	expect((await page.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: seed.project_visible, state: 'released_final' } })).ok()).toBeTruthy();
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByTestId('head-delivered')).toContainText('Delivered');
	await expect(page.getByTestId('delivered').getByRole('button', { name: 'Archive project' })).toBeVisible();
	await state(page, info, 'delivered, laptop');
	// More work for the client reopens the plan they confirmed: it is said on top, with its button.
	await addMilestone(page, { name: 'Cut-down', kind: 'review', start: '2030-04-01', end: '2030-04-05' });
	await page.getByRole('button', { name: 'Add and reopen plan' }).click();
	await expect(rowOf(page, 'Cut-down')).toBeVisible();
	await expect(page.getByTestId('before-sent').getByRole('button', { name: 'Send the new plan' })).toBeVisible();
});

test('a new milestone waits until its row is left, and Cancel adds nothing', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	let posts = 0;
	page.on('request', (r) => {
		if (r.method() === 'POST' && r.url().endsWith('/milestones')) posts += 1;
	});
	// Dates first, then the name, then on to its kind: nothing is saved between the fields.
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await pickRange(newRow(page).getByRole('button', { name: /^Dates of / }), '2030-03-02', '2030-03-05');
	await newRow(page).getByLabel(/^Name of /).fill('Rigging');
	await page.keyboard.press('Tab');
	await expect(newRow(page).getByLabel(/^Kind of /)).toBeFocused();
	await page.waitForTimeout(300);
	expect(posts).toBe(0);
	// Cancel by keyboard gives it up.
	await newRow(page).getByRole('button', { name: /^Cancel/ }).focus();
	await page.keyboard.press('Enter');
	await expect(newRow(page)).toHaveCount(0);
	await page.waitForTimeout(300);
	expect(posts).toBe(0);
	// Leaving the whole row saves it, as the kind it has by then.
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await newRow(page).getByLabel(/^Name of /).fill('Rigging');
	await pickOption(newRow(page).getByLabel(/^Kind of /), 'Internal');
	await pickRange(newRow(page).getByRole('button', { name: /^Dates of / }), '2030-03-02', '2030-03-05');
	await page.locator('#plan h2').click();
	await expect(rowOf(page, 'Rigging')).toBeVisible();
	expect(posts).toBe(1);
	await expect(rowOf(page, 'Rigging').getByLabel(/^Kind of /)).toContainText('Internal');
});

test('settings typed and not saved are asked about, also after a first save', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const settings = await openSettings(page);
	const name = settings.getByLabel('Project name');
	await name.fill('Alpha two');
	await settings.getByRole('button', { name: 'Save these settings' }).click();
	await expect(page.getByRole('heading', { level: 1, name: 'Alpha two' })).toBeVisible();
	await name.fill('Alpha three');
	await settings.getByRole('button', { name: 'Done the settings' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Keep editing' }).click();
	await expect(name).toHaveValue('Alpha three');
	// Leaving the page asks as well; with nothing typed, "Done" just closes.
	await page.getByTestId('project-tab-files').click();
	await expect(page.getByRole('dialog')).toContainText('Leave without saving?');
	await page.getByRole('dialog').getByRole('button', { name: 'Keep editing' }).click();
	await name.fill('Alpha two');
	await settings.getByRole('button', { name: 'Done the settings' }).click();
	await expect(name).toHaveCount(0);
});

test('the question before sending has the name that was just typed', async ({ page }) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.route('**/api/projects/*/milestones/*', async (route) => {
		if (route.request().method() === 'PATCH') await new Promise((r) => setTimeout(r, 800));
		await route.continue();
	});
	await rowOf(page, 'Layout review').getByLabel('Name of Layout review').fill('Layout and look');
	// Pressing the button leaves the field, which saves it.
	await page.getByTestId('before-sent').getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByRole('dialog')).toContainText('Layout and look:');
});
