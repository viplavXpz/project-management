/**
 * The one-page Create project screen (AI helper plan, Phase 2, Option A): the three fields first,
 * the plan shown live under them (template, dated milestones with their people), the people at
 * the client, the settings prefilled and marked, and Create. Each test runs on a laptop and on a
 * 390 px phone.
 *
 * From web/:  npx playwright test create-project
 */
import { rowOf } from './studio-helpers';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	lead_email: string;
	artist_email: string;
	artist_user_id: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function openNew(page: Page) {
	await page.goto('/projects/new');
	await page.locator('html[data-hydrated]').waitFor();
}

/** "Today" in India, `YYYY-MM-DD` (the studio's day, whatever the machine's zone). */
function istDay(offsetDays = 0): string {
	return new Date(Date.now() + 330 * 60_000 + offsetDays * 86_400_000).toISOString().slice(0, 10);
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** Choose a first and a last day in a date range field (the calendar follows each month). */
async function pickRange(control: Locator, start: string, end: string) {
	await control.click();
	const page = control.page();
	const calendar = page.locator('.ui-cal');
	const heading = calendar.locator('.ui-cal__heading');
	for (const ymd of [start, end]) {
		const [year, month] = ymd.split('-').map(Number);
		for (let step = 0; step < 240; step++) {
			const [name, y] = ((await heading.textContent()) ?? '').trim().split(/\s+/);
			const shown = Number(y) * 12 + MONTHS.indexOf(name);
			const wanted = year * 12 + (month - 1);
			if (shown === wanted) break;
			await calendar.locator('.ui-cal__nav').nth(shown < wanted ? 1 : 0).click();
		}
		await calendar.locator(`.ui-cal__day[data-value="${ymd}"]`).click();
	}
	await expect(calendar).toHaveCount(0);
}

const rows = (page: Page) => page.getByTestId('draft-row');
const rowNamed = (page: Page, name: string) => page.locator(`[data-testid="draft-row"][data-name="${name}"]`);
/** The plan's milestones as the screen shows them, in order. */
const expectPlan = (page: Page, names: string[]) =>
	expect.poll(() => rows(page).evaluateAll((all) => all.map((r) => (r as HTMLElement).dataset.name))).toEqual(names);
/** Choose something in a milestone's "..." menu. */
async function inMenu(page: Page, milestone: string, item: string) {
	await page.getByRole('button', { name: `More for ${milestone}`, exact: true }).click();
	await page.getByRole('menuitem', { name: item, exact: true }).click();
}
const company = (page: Page) => page.getByRole('combobox', { name: 'Company', exact: true });

/** The three things asked for. */
async function basics(page: Page, client: string, name: string, delivery: string) {
	await company(page).fill(client);
	await page.getByLabel('Project name').fill(name);
	await pickDate(page.getByLabel('Delivery date'), delivery);
}

/** The project the draft made, through the API. */
async function milestonesOf(page: Page, id: string) {
	const res = await page.request.get(`/api/projects/${id}/milestones`);
	expect(res.ok()).toBeTruthy();
	return (await res.json()) as { name: string; kind: string; planned_start: string; planned_end: string; assignees?: { name: string }[] }[];
}
const projectId = (page: Page) => /\/projects\/([0-9a-f-]{36})$/.exec(page.url())?.[1] ?? '';

for (const [width, viewport] of [
	['a laptop', { width: 1280, height: 800 }],
	['a 390px phone', { width: 390, height: 844 }]
] as const) {
	test.describe(`on ${width}`, () => {
		test.use({ viewport });

		test('the simplest project is four actions: company, name, date, Create @ci', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			// Before anything is typed, the plan and the settings are there, prefilled and said to be the usual.
			await expect(page.getByRole('button', { name: '3D product video', pressed: true })).toBeVisible();
			await expect(page.getByTestId('usual-template')).toHaveText('3D product video is the usual plan template.');
			await expect(page.getByTestId('draft-settings')).toContainText('3 review rounds included (usual)');
			await expect(page.getByTestId('draft-settings')).toContainText('Artists share their own versions (usual)');
			await expect(page.getByTestId('create-note')).toHaveText('Still needed: a client, a project name, a delivery date.');

			await basics(page, 'Kestrel Films', 'Spring film', '2030-03-29');
			await expect(page.getByText('Existing client: Kestrel Films')).toBeVisible();
			await expect(rows(page)).toHaveCount(3);
			await expect(rowNamed(page, 'Final delivery')).toContainText('29 Mar 2030');
			await expect(page.getByTestId('create-note')).toHaveText('The client is told nothing until you send the plan.');
			// Nothing else is chosen: the template and settings stay the studio's usual, unsaid.
			const [req] = await Promise.all([
				page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/api/projects/draft')),
				page.getByRole('button', { name: 'Create project' }).click()
			]);
			const body = req.postDataJSON();
			expect(body).toMatchObject({ name: 'Spring film', delivery_date: '2030-03-29', client_people: [] });
			expect(body.company.id).toBeTruthy();
			expect(body.template_id).toBeUndefined();
			expect(body.milestones).toBeUndefined();

			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			await expect(page.getByRole('heading', { name: 'Spring film' })).toBeVisible();
			const made = await milestonesOf(page, projectId(page));
			expect(made.map((m) => m.name)).toEqual(['Layout review', 'Lighting', 'Final delivery']);
			expect(made[2].planned_end).toBe('2030-03-29');
			// The project page says what is left: nobody on the work, nobody at the client, the plan.
			const before = page.getByTestId('before-sent');
			await expect(before.getByTestId('before-item').filter({ hasText: 'Nobody is on 2 milestones' })).toContainText('Layout review and Lighting');
			await expect(before.getByTestId('before-item').filter({ hasText: 'Nobody at Kestrel Films can sign in to confirm' }).getByRole('button', { name: 'Add a person' })).toBeVisible();
			await expect(before.getByRole('button', { name: 'Send plan' })).toBeVisible();
		});

		test('changing the plan template redraws the dates', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			const made = await page.request.post('/api/templates', {
				data: {
					name: 'Short social',
					items: [
						{ name: 'Animation', kind: 'internal', length_days: 4 },
						{ name: 'Client review', kind: 'review', length_days: 2 },
						{ name: 'Final delivery', kind: 'delivery', length_days: 1 }
					]
				}
			});
			expect(made.status()).toBe(201);
			await openNew(page);
			const delivery = istDay(60);
			await basics(page, 'Kestrel Films', 'Template swap', delivery);
			await expectPlan(page, ['Layout review', 'Lighting', 'Final delivery']);
			const before = await rowNamed(page, 'Layout review').getByRole('button', { name: /^Dates of Layout review/ }).textContent();

			await page.getByRole('button', { name: 'Short social' }).click();
			await expect(page.getByRole('button', { name: 'Short social', pressed: true })).toBeVisible();
			await expectPlan(page, ['Animation', 'Client review', 'Final delivery']);
			const first = rowNamed(page, 'Animation').getByRole('button', { name: /^Dates of Animation/ });
			await expect(first).not.toHaveText(before ?? '');
			// The usual template is not the one shown any more: no "usual" note.
			await expect(page.getByTestId('usual-template')).toHaveCount(0);

			await page.getByRole('button', { name: 'No plan template' }).click();
			await expectPlan(page, ['Final delivery']);
			await expect(rowNamed(page, 'Final delivery')).toContainText('every plan ends with it');
		});

		test('a date set on the plan is kept on Create', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			await basics(page, 'Kestrel Films', 'Pinned dates', '2030-03-29');
			const lighting = rowNamed(page, 'Lighting');
			await pickRange(lighting.getByRole('button', { name: /^Dates of Lighting/ }), '2030-03-04', '2030-03-15');
			await expect(lighting.getByRole('button', { name: /^Dates of Lighting/ })).toHaveText('Mon 4 Mar 2030 to Fri 15 Mar 2030');
			await expect(lighting.getByRole('button', { name: 'Work out the dates of Lighting again' })).toBeVisible();

			const [req] = await Promise.all([
				page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/api/projects/draft')),
				page.getByRole('button', { name: 'Create project' }).click()
			]);
			// The plan goes as it was shown, the template with it.
			expect(req.postDataJSON().template_id).toBeTruthy();
			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			const made = await milestonesOf(page, projectId(page));
			const lit = made.find((m) => m.name === 'Lighting')!;
			expect([lit.planned_start, lit.planned_end]).toEqual(['2030-03-04', '2030-03-15']);
			expect(made.find((m) => m.kind === 'delivery')?.planned_end).toBe('2030-03-29');
		});

		test('milestones are renamed, added, moved and removed before Create, each with its people @ci', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			await basics(page, 'Kestrel Films', 'Own plan', '2030-03-29');
			await expect(rowNamed(page, 'Lighting').getByRole('button', { name: /^Dates of Lighting/ })).toBeVisible();

			// Someone on Lighting, then everything else moves around it.
			const people = page.getByRole('combobox', { name: 'People on Lighting' });
			await people.click();
			await people.pressSequentially('Arj');
			await page.getByRole('option', { name: /^Arjun/ }).click();
			await page.keyboard.press('Escape');

			// Typing keeps its place while the preview answers.
			const first = page.getByLabel('Name of Layout review');
			await first.click();
			await page.keyboard.press('End');
			await page.keyboard.type(' one', { delay: 150 });
			await expect(page.getByLabel('Name of Layout review one')).toBeFocused();
			await expect(page.getByTestId('plan-changed')).toContainText('Changed from 3D product video');
			await pickOption(rowNamed(page, 'Lighting').getByLabel('Kind of Lighting'), 'Review');

			// A new one before the final delivery, named where the cursor lands; Enter does not create the project.
			await page.getByRole('button', { name: 'Add a milestone' }).click();
			await expect(page.getByLabel('Name of milestone 3')).toBeFocused();
			await page.keyboard.type('Grade');
			await page.keyboard.press('Enter');
			await expect(page).toHaveURL(/\/projects\/new$/);
			await expectPlan(page, ['Layout review one', 'Lighting', 'Grade', 'Final delivery']);
			await expect(rowNamed(page, 'Grade').getByRole('button', { name: /^Dates of Grade/ })).toBeVisible();

			await inMenu(page, 'Lighting', 'Move up');
			await expectPlan(page, ['Lighting', 'Layout review one', 'Grade', 'Final delivery']);
			await expect(rowNamed(page, 'Lighting').getByRole('list', { name: 'Chosen' })).toContainText('Arjun');
			await expect(rowNamed(page, 'Layout review one').getByRole('list', { name: 'Chosen' })).toHaveCount(0);
			await inMenu(page, 'Layout review one', 'Remove');
			await inMenu(page, 'Lighting', 'Add a milestone after it');
			await expect(page.getByLabel('Name of milestone 2')).toBeFocused();
			await page.keyboard.type('Look');
			await expectPlan(page, ['Lighting', 'Look', 'Grade', 'Final delivery']);
			// The final delivery stays last: it has no Remove, and nothing goes past it.
			await page.getByRole('button', { name: 'More for Final delivery' }).click();
			await expect(page.getByRole('menuitem')).toHaveText(['Add a milestone before it']);
			await page.keyboard.press('Escape');
			const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
			expect(fits, 'no sideways scrolling').toBe(true);

			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			const made = await milestonesOf(page, projectId(page));
			expect(made.map((m) => [m.name, m.kind, (m.assignees ?? []).map((a) => a.name)])).toEqual([
				['Lighting', 'review', ['Arjun']],
				['Look', 'internal', []],
				['Grade', 'internal', []],
				['Final delivery', 'delivery', []]
			]);
			expect(made[3].planned_end).toBe('2030-03-29');
		});

		test('going back to the template asks first, and a milestone without a name is named before Create', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			await basics(page, 'Kestrel Films', 'Back again', '2030-03-29');
			await page.getByRole('button', { name: 'Add a milestone' }).click();
			await expect(page.getByLabel('Name of milestone 3')).toBeFocused();
			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page.getByText('Give this milestone a name.')).toBeVisible();
			await expect(page.getByLabel('Name of milestone 3')).toBeFocused();
			await expect(page).toHaveURL(/\/projects\/new$/);

			const back = page.getByTestId('plan-changed').getByRole('button', { name: 'Go back to 3D product video' });
			await back.click();
			await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
			await expect(rows(page)).toHaveCount(4);
			await back.click();
			await page.getByRole('dialog').getByRole('button', { name: 'Use 3D product video' }).click();
			await expectPlan(page, ['Layout review', 'Lighting', 'Final delivery']);
			await expect(page.getByTestId('plan-changed')).toHaveCount(0);
			await expect(page.getByRole('button', { name: '3D product video', pressed: true })).toBeVisible();
		});

		test('a prospect becomes a client on Create', async ({ page }) => {
			await signInAs(page, seed.admin_email);
			const res = await page.request.post('/api/companies', { data: { name: 'Bluefin Apparel', as_client: false } });
			expect(res.ok(), await res.text()).toBeTruthy();
			const bluefin = (await res.json()).id as string;
			await openNew(page);
			await basics(page, 'Bluefin Apparel (prospect)', 'Bluefin launch', '2030-03-29');
			await expect(page.getByText('Bluefin Apparel is a prospect: it becomes a client when you create the project')).toBeVisible();
			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			await expect(page.locator('header').getByText('Bluefin Apparel')).toBeVisible();
			const clients = await (await page.request.get('/api/companies?stage=client&limit=200')).json();
			expect((clients.items as { id: string }[]).map((c) => c.id)).toContain(bluefin);
		});

		test('an artist creates a project they run, and is on every milestone', async ({ page, playwright }) => {
			// Arjun becomes the built-in Artist, who runs their own projects.
			const admin = await playwright.request.newContext({ baseURL: WEB });
			expect((await admin.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
			const roles = (await (await admin.get('/api/admin/roles')).json()) as { id: string; name: string }[];
			const artist = roles.find((r) => r.name === 'Artist');
			expect(artist, 'the built-in Artist role').toBeTruthy();
			expect((await admin.patch(`/api/admin/users/${seed.artist_user_id}`, { data: { role_id: artist!.id } })).ok()).toBeTruthy();
			await admin.dispose();

			await signInAs(page, seed.artist_email);
			await openNew(page);
			await expect(page.getByTestId('creator-note')).toHaveText('You are on every milestone, as you run this project.');
			await basics(page, 'Kestrel Films', 'Arjun turntable', '2030-03-29');
			await expect(rowNamed(page, 'Lighting')).toContainText('Arjun');
			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			await expect(page.getByRole('heading', { name: 'Arjun turntable' })).toBeVisible();
			const made = await milestonesOf(page, projectId(page));
			for (const m of made) expect(m.assignees?.map((a) => a.name), m.name).toContain('Arjun');
		});

		test('a delivery too soon is said at once, with a day that fits', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			await basics(page, 'Kestrel Films', 'Rush job', istDay());
			const soon = page.getByTestId('delivery-note').filter({ hasText: /until then: too few for this plan/ });
			await expect(soon).toBeVisible();
			const later = page.getByRole('button', { name: /^Deliver on / }).first();
			await later.click();
			await expect(soon).toHaveCount(0);
			await expect(page.getByLabel('Delivery date')).not.toHaveAttribute('data-value', istDay());
		});

		test('the page fits the screen and Create says what is missing', async ({ page }) => {
			await signInAs(page, seed.lead_email);
			await openNew(page);
			await page.getByLabel('Project name').fill('Only a name');
			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page.getByText('Type the client’s name.')).toBeVisible();
			await expect(page.getByText('Choose the delivery date.')).toBeVisible();
			await expect(page.getByText('Enter a project name.')).toHaveCount(0);
			await expect(company(page)).toBeFocused();
			await expect(page).toHaveURL(/\/projects\/new$/);
			const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
			expect(fits, 'no sideways scrolling').toBe(true);
		});
	});
}

test('after Create, the milestones are edited on the project page by a Lead, an Admin and the artist who runs it', async ({ page, playwright }) => {
	const admin = await playwright.request.newContext({ baseURL: WEB });
	expect((await admin.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const roles = (await (await admin.get('/api/admin/roles')).json()) as { id: string; name: string }[];
	expect((await admin.patch(`/api/admin/users/${seed.artist_user_id}`, { data: { role_id: roles.find((r) => r.name === 'Artist')!.id } })).ok()).toBeTruthy();
	await admin.dispose();
	for (const email of [seed.lead_email, seed.admin_email, seed.artist_email]) {
		await signInAs(page, email);
		await openNew(page);
		await basics(page, 'Kestrel Films', `Edited by ${email}`, '2030-03-29');
		await page.getByLabel('Name of Lighting').fill('Light');
		await page.getByRole('button', { name: 'Create project' }).click();
		await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
		await page.locator('html[data-hydrated]').waitFor();
		// The same field as on Create, saved on leaving it.
		await page.getByLabel('Name of Light', { exact: true }).fill('Lighting and look');
		await page.keyboard.press('Tab');
		await expect(rowOf(page, 'Lighting and look')).toBeVisible();
		expect((await milestonesOf(page, projectId(page))).map((m) => m.name), email).toEqual(['Layout review', 'Lighting and look', 'Final delivery']);
	}
});

test('a client person is invited with the project, and a bad contact is named in place', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await openNew(page);
	await basics(page, 'Kestrel Films', 'With Maya', '2030-03-29');
	const person = page.getByTestId('client-person').first();
	await person.getByLabel('Person 1 name').fill('Maya Shah');
	await person.getByLabel('Person 1 email or WhatsApp number').fill('maya@');
	await person.getByLabel('Person 1 email or WhatsApp number').blur();
	await expect(person.getByRole('alert')).toHaveText('Enter an email address, or a real WhatsApp number with the country code.');
	await person.getByLabel('Person 1 email or WhatsApp number').fill('maya@kestrel.example');
	await expect(person).toContainText('Emailed when you send the plan.');
	await expect(person.getByRole('alert')).toHaveCount(0);
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	await expect(page.getByTestId('before-sent')).toContainText('Maya Shah is added');
});

test('each client person has fields named by their place', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await openNew(page);
	await page.getByRole('button', { name: 'Add a person' }).click();
	await page.getByRole('button', { name: 'Add a person' }).click();
	await page.getByLabel('Person 2 name').fill('Second Person');
	await expect(page.getByLabel('Person 2 name')).toHaveValue('Second Person');
	await expect(page.getByLabel('Person 1 name')).toHaveValue('');
	await expect(page.getByLabel('Person 2 email or WhatsApp number')).toBeVisible();
});
