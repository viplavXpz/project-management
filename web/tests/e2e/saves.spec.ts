import { expect, test, type APIRequestContext, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

// How every screen saves (the shared mutate helper, review fixes F-1..F-23): a second click while
// a save runs does nothing, a lost connection says so, a stale page reloads itself, focus stays
// where the person was, untouched fields follow other people's saves, and dropdowns never save
// on their own.

type Playwright = PlaywrightWorkerArgs['playwright'];


interface Seed {
	admin_email: string;
	lead_email: string;
	lead_user_id: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
	project_hidden: string;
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

async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

/** A second, browser-less session (another producer working at the same time). */
async function session(playwright: Playwright, email: string): Promise<APIRequestContext> {
	const ctx = await playwright.request.newContext({ baseURL: WEB });
	const res = await ctx.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
	return ctx;
}

async function milestoneId(ctx: APIRequestContext, name: string): Promise<string> {
	const list = await (await ctx.get(`/api/projects/${seed.project_visible}/milestones`)).json();
	return list.find((m: { name: string }) => m.name === name).id;
}

function toast(page: Page, text: string) {
	return page.getByTestId('toast').filter({ hasText: text });
}

test('a second click while a save runs sends nothing more and is not reported as saved', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	let posts = 0;
	let release: () => void = () => {};
	const held = new Promise<void>((r) => (release = r));
	await page.route('**/api/projects/*/delay-flags', async (route) => {
		if (route.request().method() !== 'POST') return route.continue();
		posts += 1;
		await held;
		await route.continue();
	});
	await page.getByLabel('Expected on').fill('2030-03-04');
	await page.getByLabel('Arrived on').fill('2030-03-06');
	const record = page.getByRole('button', { name: 'Record delay' });
	await record.click();
	// Busy: the button stays focusable (aria-disabled), so a second click reaches it and is skipped.
	await expect(record).toHaveAttribute('aria-disabled', 'true');
	// Playwright waits for aria-disabled to clear; a person's click does not, so click regardless.
	await record.click({ force: true });
	release();
	await expect(toast(page, 'Delay recorded')).toHaveCount(1);
	await expect(page.getByTestId('delay-flag')).toHaveCount(1);
	expect(posts).toBe(1);
});

test('a lost connection says so, keeps what was typed and leaves the button usable', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.route('**/api/projects/*/note', (route) => route.abort('internetdisconnected'));
	const field = page.getByLabel('One line the client sees on their project page');
	await field.fill('Render queue is busy');
	await page.getByRole('button', { name: 'Save note' }).click();
	const note = page.getByRole('region', { name: 'Studio note' });
	await expect(note.getByRole('alert')).toContainText('could not reach the server');
	await expect(field).toHaveValue('Render queue is busy');
	await expect(page.getByRole('button', { name: 'Save note' })).toBeEnabled();
	await expect(page.getByRole('button', { name: 'Save note' })).not.toHaveAttribute('aria-disabled', 'true');
});

test('a lost session links to sign-in and back to this page @ci', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.route('**/api/projects/*/note', (route) =>
		route.fulfill({ status: 401, contentType: 'application/json', body: '{"error":"unauthenticated"}' })
	);
	await page.getByLabel('One line the client sees on their project page').fill('Anything');
	await page.getByRole('button', { name: 'Save note' }).click();
	const link = page.getByRole('region', { name: 'Studio note' }).getByRole('link', { name: 'Sign in again' });
	await expect(link).toBeVisible();
	expect(await link.getAttribute('href')).toBe(
		`/sign-in?return_to=${encodeURIComponent(`/projects/${seed.project_visible}`)}`
	);
});

test('a stale refusal reloads the page so it shows what is true now', async ({ page, playwright }) => {
	// A page that misses live updates (they would show the new milestone before the click).
	await page.route('**/api/live**', (route) => route.abort());
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	// Someone else adds a milestone: this page's order is now out of date.
	const other = await session(playwright, seed.lead_email);
	const added = await other.post(`/api/projects/${seed.project_visible}/milestones`, {
		data: { name: 'Lighting pass', kind: 'internal', planned_start: '2030-03-02', planned_end: '2030-03-04' }
	});
	expect(added.status()).toBe(201);
	await other.dispose();
	await expect(page.getByRole('article', { name: 'Lighting pass' })).toHaveCount(0);

	await page.getByRole('button', { name: 'Move Modelling down' }).click();
	await expect(page.getByRole('region', { name: 'Milestones' }).getByRole('alert').first()).toContainText(
		'milestone list changed'
	);
	// The refusal reloaded the data: the other producer's milestone is on screen without a reload.
	await expect(page.getByRole('article', { name: 'Lighting pass' })).toBeVisible();
});

test('after a keyboard save, focus stays on the button that saved', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByLabel('One line the client sees on their project page').fill('Renders on Friday');
	const save = page.getByRole('button', { name: 'Save note' });
	await save.focus();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Note saved')).toBeVisible();
	await expect(save).toBeFocused();
});

test('when the saving button is gone, focus goes to its card, not the top of the page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByRole('article', { name: 'Layout review' });
	await card.getByLabel('Name').fill('Layout review v2');
	const save = card.getByRole('button', { name: 'Save milestone' });
	await save.focus();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Milestone saved')).toBeVisible();
	// "Save milestone" is disabled again (nothing left to save): focus is on the card's title.
	const renamed = page.getByRole('article', { name: 'Layout review v2' });
	await expect(renamed.locator('.title')).toBeFocused();
	expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('a field nobody touched follows another producer, and a save sends only what changed', async ({
	page,
	playwright
}) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByRole('article', { name: 'Layout review' });
	const endBefore = await card.getByLabel('Ends').inputValue();

	// Another producer moves the end date.
	const other = await session(playwright, seed.lead_email);
	const id = await milestoneId(other, 'Layout review');
	const moved = await other.patch(`/api/projects/${seed.project_visible}/milestones/${id}`, {
		data: { planned_end: '2030-03-13' }
	});
	expect(moved.ok()).toBeTruthy();
	await other.dispose();
	expect(endBefore).not.toBe('2030-03-13');

	// Any save on the page reloads the data: the untouched End field follows.
	await page.getByLabel('One line the client sees on their project page').fill('Reload trigger');
	await page.getByRole('button', { name: 'Save note' }).click();
	await expect(toast(page, 'Note saved')).toBeVisible();
	await expect(card.getByLabel('Ends')).toHaveValue('2030-03-13');

	// Renaming sends the name only: never the dates this page loaded earlier.
	await card.getByLabel('Name').fill('Layout review (final)');
	const [req] = await Promise.all([
		page.waitForRequest((r) => r.method() === 'PATCH' && r.url().includes(`/milestones/${id}`)),
		card.getByRole('button', { name: 'Save milestone' }).click()
	]);
	expect(Object.keys(req.postDataJSON())).toEqual(['name']);
	await expect(page.getByRole('article', { name: 'Layout review (final)' }).getByLabel('Ends')).toHaveValue(
		'2030-03-13'
	);
});

test('a status dropdown saves only with Set status, and a refusal shows the real status', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	let puts = 0;
	page.on('request', (r) => {
		if (r.method() === 'PUT' && r.url().endsWith('/status')) puts += 1;
	});
	const card = page.getByRole('article', { name: 'Modelling' });
	const status = card.getByRole('combobox', { name: 'Status' });
	await status.selectOption('in_progress');
	await status.selectOption('done');
	await page.waitForTimeout(300);
	expect(puts, 'choosing in the list saves nothing').toBe(0);

	// A refusal (forced here) puts the list back to the status the milestone really has.
	await page.route('**/milestones/*/status', (route) =>
		route.fulfill({ status: 422, contentType: 'application/json', body: '{"error":"has_tasks"}' })
	);
	await card.getByRole('button', { name: 'Set status' }).click();
	await expect(card.getByRole('alert')).toContainText('split into tasks');
	await expect(status).toHaveValue('not_started');
	await page.unroute('**/milestones/*/status');

	await status.selectOption('in_progress');
	await card.getByRole('button', { name: 'Set status' }).click();
	await expect(toast(page, 'Status set to In progress')).toBeVisible();
	await expect(status).toHaveValue('in_progress');
});

test('the new-milestone kind the person chose survives a reload of the page data', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const company = (await (await page.request.get('/api/companies')).json())[0].id;
	const made = await page.request.post('/api/projects', { data: { company_id: company, code: 'QA-KIND', name: 'Kind test' } });
	expect(made.status()).toBe(201);
	const { id } = await made.json();
	await open(page, `/projects/${id}`);
	await page.getByLabel('New milestone name').fill('Storyboard');
	await page.getByLabel('New milestone kind').selectOption('review');
	await page.getByLabel('New milestone starts').fill('2030-03-02');
	await page.getByLabel('New milestone ends').fill('2030-03-05');
	await page.getByRole('button', { name: 'Add milestone' }).click();
	await expect(page.getByRole('article', { name: 'Storyboard' })).toBeVisible();
	// With no final delivery yet the form now offers one by default…
	await expect(page.getByLabel('New milestone kind')).toHaveValue('delivery');
	// …but once the person picks a kind, reloads (any save) never change it back.
	await page.getByLabel('New milestone kind').selectOption('review');
	await page.getByLabel('One line the client sees on their project page').fill('Reload trigger');
	await page.getByRole('button', { name: 'Save note' }).click();
	await expect(toast(page, 'Note saved')).toBeVisible();
	await expect(page.getByLabel('New milestone kind')).toHaveValue('review');
});

test('a project is never filed under the old company while a new one is being added', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	await page.getByRole('button', { name: 'Add a client company' }).click();
	await page.getByLabel('New company name').fill('Falcon Films');
	await page.getByLabel('Project code').fill('QA-CO-1');
	await page.getByLabel('Project name').fill('Wrong company?');
	let created = 0;
	page.on('request', (r) => {
		if (r.method() === 'POST' && r.url().endsWith('/api/projects')) created += 1;
	});
	await page.getByRole('button', { name: 'Create project' }).click();
	await expect(page.getByText('Save the new company first')).toBeVisible();
	await expect(page).toHaveURL(/\/projects\/new$/);
	await expect(page.getByLabel('New company name')).toBeFocused();
	expect(created).toBe(0);

	await page.getByRole('button', { name: 'Save company' }).click();
	await expect(page.getByLabel('Client company')).toHaveValue(/.+/);
	await expect(page.getByLabel('Client company').locator('option:checked')).toHaveText('Falcon Films');
});

test('the admin role list saves only when an option is picked, never while arrowing', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/people');
	let patches = 0;
	page.on('request', (r) => {
		if (r.method() === 'PATCH' && r.url().includes('/api/admin/users/')) patches += 1;
	});
	const role = page.getByRole('combobox', { name: 'Role for Arjun' });
	// Arrowing through the open list grants nothing: it only moves the highlight.
	await role.focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('ArrowDown');
	await page.waitForTimeout(300);
	expect(patches, 'moving in the list saves nothing').toBe(0);
	await page.keyboard.press('Escape');
	await expect(page.getByRole('dialog')).toHaveCount(0);
	expect(patches).toBe(0);
	// Picking Lead (a raise) asks first; nothing is sent until it is confirmed.
	await role.click();
	await page.getByRole('option', { name: 'Lead', exact: true }).click();
	await expect(page.getByRole('dialog')).toContainText('Make Arjun a Lead?');
	expect(patches).toBe(0);
	await page.getByRole('dialog').getByRole('button', { name: 'Make Lead' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Arjun is now Lead' })).toBeVisible();
	expect(patches).toBe(1);
});

test('the people screen only offers what this admin can do', async ({ page, playwright }) => {
	// A people-only admin: manages users, but has no preview and no roles permission.
	const admin = await session(playwright, seed.admin_email);
	const role = await admin.post('/api/admin/roles', {
		data: { side: 'studio', name: 'People desk', caps: ['users.manage'], project_scope: 'all' }
	});
	expect(role.status()).toBe(201);
	const roleId = (await role.json()).id;
	expect((await admin.patch(`/api/admin/users/${seed.lead_user_id}`, { data: { role_id: roleId } })).ok()).toBeTruthy();
	await admin.dispose();

	await signInAs(page, seed.lead_email);
	await open(page, '/admin/people');
	await expect(page.getByRole('heading', { name: 'People' })).toBeVisible();
	await expect(page.getByRole('button', { name: /^Preview as/ })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Invite', exact: true })).toHaveCount(0);
});

test('a cancelled invitation offers Remove, not Cancel invitation', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	const people = await (await page.request.get(`/api/projects/${seed.project_visible}/people`)).json();
	const clientRole = people.roles[0].id;
	const invited = await page.request.post(`/api/projects/${seed.project_visible}/invitations`, {
		data: { display_name: 'Wanda Withdrawn', email: 'wanda@kestrel.com', role_id: clientRole }
	});
	expect(invited.status()).toBe(201);
	const after = await (await page.request.get(`/api/projects/${seed.project_visible}/people`)).json();
	const wanda = after.people.find((p: { name: string }) => p.name === 'Wanda Withdrawn');
	expect((await page.request.delete(`/api/admin/invitations/${wanda.invitation_id}`)).ok()).toBeTruthy();

	await open(page, `/projects/${seed.project_visible}`);
	const row = page.getByTestId('project-person').filter({ hasText: 'Wanda Withdrawn' });
	await expect(row).toContainText('Invitation cancelled');
	await expect(row.getByRole('button', { name: /^Cancel invitation/ })).toHaveCount(0);
	await expect(row.getByRole('button', { name: 'Remove Wanda Withdrawn from the project' })).toBeVisible();
});

test('a counter filter never lists archived projects', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/plan/send`)).status()).toBe(200);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/archive`)).ok()).toBeTruthy();
	await open(page, '/?archived=1&filter=waiting');
	await expect(page.getByRole('link', { name: /0\s+waiting on client/ })).toBeVisible();
	await expect(page.getByRole('link', { name: 'Alpha' })).toHaveCount(0);
	await open(page, '/?archived=1');
	await expect(page.getByRole('link', { name: 'Alpha' })).toBeVisible();
});

test('a holiday saves by itself, Enter in its field adds it, and Undo takes it back', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/calendar');
	await page.getByLabel('Holiday date').fill('2030-12-25');
	await page.getByLabel('Holiday name').fill('Christmas');
	await page.getByLabel('Holiday name').press('Enter');
	// Saved the moment it is added: no second Save, nothing to forget.
	await expect(page.getByTestId('toast').filter({ hasText: 'Christmas added' })).toBeVisible();
	await expect(page.getByTestId('holiday-row').filter({ hasText: 'Christmas' })).toBeVisible();
	await expect(page.getByLabel('Holiday name')).toHaveValue('');
	await expect(page.getByRole('button', { name: 'Save calendar' })).toHaveCount(0);
	const holidays = async () => ((await (await page.request.get('/api/admin/calendar')).json()) as { holidays: { name: string }[] }).holidays;
	expect((await holidays()).map((h) => h.name)).toEqual(['Christmas']);
	await page.getByTestId('toast').filter({ hasText: 'Christmas added' }).getByRole('button', { name: 'Undo' }).click();
	await expect(page.getByTestId('holiday-row')).toHaveCount(0);
	await expect.poll(async () => (await holidays()).length).toBe(0);
});

test('two quick calendar changes both arrive', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/calendar');
	await page.getByLabel('Saturday').uncheck();
	await page.getByLabel('Sunday').check();
	await expect.poll(async () => ((await (await page.request.get('/api/admin/calendar')).json()) as { weekdays: number[] }).weekdays).toEqual([1, 2, 3, 4, 5, 7]);
});

test('the same error twice is announced twice', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/clients');
	await page.getByRole('button', { name: 'Add client' }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Company name').fill('kestrel films');
	await dialog.getByRole('button', { name: 'Add client' }).click();
	const alert = dialog.getByRole('alert');
	await expect(alert).toContainText('already exists');
	await alert.evaluate((el) => ((el as HTMLElement).dataset.first = 'yes'));
	await dialog.getByRole('button', { name: 'Add client' }).click();
	await expect(alert).toContainText('already exists');
	// A fresh alert element: screen readers read it again.
	await expect(alert).not.toHaveAttribute('data-first', 'yes');
});

test('the role type switch is plain links, and turn glyphs are not read aloud', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/admin/roles');
	await expect(page.getByRole('tablist')).toHaveCount(0);
	const nav = page.getByRole('navigation', { name: 'Role type' });
	await expect(nav.getByRole('link', { name: 'Studio' })).toHaveAttribute('aria-current', 'page');
	await expect(nav.getByRole('link', { name: 'Client' })).not.toHaveAttribute('aria-current', 'page');

	await open(page, `/projects/${seed.project_visible}`);
	const glyph = page.locator('.turn [aria-hidden="true"]').first();
	await expect(glyph).toHaveText(/[◔◑]/);
});

test('after adding a task, focus goes to the button that adds the next one', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByRole('article', { name: 'Modelling' });
	await card.getByRole('button', { name: 'Split into tasks' }).click();
	await card.getByLabel('Task name').fill('Base mesh');
	const add = card.getByRole('button', { name: 'Add task' });
	await add.focus();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Task added')).toBeVisible();
	// The form closed with its button: focus is on "Add a task", never the top of the page.
	await expect(card.getByRole('button', { name: 'Add a task' })).toBeFocused();
	expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('after saving project details, focus goes to the button that opens them', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const details = page.getByRole('region', { name: 'Project details' });
	await details.getByRole('button', { name: 'Edit details' }).click();
	await details.getByLabel('Project name').fill('Alpha renamed');
	const save = details.getByRole('button', { name: 'Save details' });
	await save.focus();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Project details saved')).toBeVisible();
	await expect(details.getByRole('button', { name: 'Edit details' })).toBeFocused();
	expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('a refused status change puts focus on the status select, not the top of the page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByRole('article', { name: 'Final delivery' });
	// SPEC-1: only a release finishes the delivery, so Done is not offered.
	await expect(card.getByLabel('Status').locator('option', { hasText: 'Done' })).toHaveCount(0);
	// Any refusal will do: the server's answer is replaced.
	await page.route('**/milestones/*/status', (route) =>
		route.fulfill({ status: 422, json: { error: 'delivery_by_release' } })
	);
	await card.getByLabel('Status').selectOption('in_progress');
	const set = card.getByRole('button', { name: 'Set status' });
	await set.focus();
	await page.keyboard.press('Enter');
	await expect(card.getByRole('alert')).toContainText('done when the masters are released');
	await expect(card.getByRole('button', { name: 'Set status' })).toHaveCount(0);
	await expect(card.getByLabel('Status')).toBeFocused();
});
