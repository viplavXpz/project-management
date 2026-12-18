import { expect, test, type APIRequestContext, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';
import { addMilestone, chooseFrom, newRow, openMilestone, openPeople, openSettings, panelOf, pickPeople, rowOf } from './studio-helpers';
import { pickDate, pickOption } from './controls';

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

/** Write the note to the client through its dialog. */
async function writeNote(page: Page, text: string) {
	await page.getByRole('button', { name: /note to the client$/ }).click();
	const dialog = page.getByRole('dialog', { name: 'Note to the client' });
	await dialog.getByRole('textbox').fill(text);
	return dialog;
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
	await page.getByTestId('project-settings').getByRole('button', { name: /^See or add one/ }).click();
	await pickDate(page.getByLabel('Expected on'), '2030-03-04');
	await pickDate(page.getByLabel('Arrived on'), '2030-03-06');
	const record = panelOf(page).locator('button[type="submit"]');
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
	const note = await writeNote(page, 'Render queue is busy');
	const field = note.getByRole('textbox');
	await note.getByRole('button', { name: 'Save note' }).click();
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
	const note = await writeNote(page, 'Anything');
	await note.getByRole('button', { name: 'Save note' }).click();
	const link = note.getByRole('link', { name: 'Sign in again' });
	await expect(link).toBeVisible();
	expect(await link.getAttribute('href')).toBe(
		`/sign-in?return_to=${encodeURIComponent(`/projects/${seed.project_visible}`)}`
	);
});

test('a stale refusal reloads the page so it shows what is true now', async ({ page, playwright }) => {
	// A page that misses live updates (they would show the new milestone before the click).
	await page.route('**/api/live**', (route) => route.abort());
	await signInAs(page, seed.lead_email);
	// UX D4: rows move by hand only in the order by hand (date order sorts them itself).
	expect((await page.request.put(`/api/projects/${seed.project_visible}/milestones/order`, { data: { order: 'manual' } })).ok()).toBeTruthy();
	await open(page, `/projects/${seed.project_visible}`);
	// Someone else adds a milestone: this page's order is now out of date.
	const other = await session(playwright, seed.lead_email);
	const added = await other.post(`/api/projects/${seed.project_visible}/milestones`, {
		data: { name: 'Lighting pass', kind: 'internal', planned_start: '2030-03-02', planned_end: '2030-03-04' }
	});
	expect(added.status()).toBe(201);
	await other.dispose();
	await expect(rowOf(page, 'Lighting pass')).toHaveCount(0);

	await chooseFrom(page, 'Modelling', 'Move down');
	await expect(page.getByRole('region', { name: 'Plan' }).getByRole('alert').first()).toContainText('milestone list changed');
	// The refusal reloaded the data: the other producer's milestone is on screen without a reload.
	await expect(rowOf(page, 'Lighting pass')).toBeVisible();
});

test('after a keyboard save, focus goes back to the button that opened the dialog', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await writeNote(page, 'Renders on Friday');
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Note saved')).toBeVisible();
	await expect(page.getByRole('button', { name: 'Change the note to the client' })).toBeVisible();
	expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('when the saving button is gone, focus goes to the panel, not the top of the page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const panel = await openMilestone(page, 'Layout review');
	// At rest there is nothing to save, so no Save either.
	await expect(panel.getByRole('button', { name: 'Save milestone' })).toHaveCount(0);
	await panel.getByLabel('Name').fill('Layout review v2');
	const save = panel.getByRole('button', { name: 'Save milestone' });
	await save.focus();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Milestone saved')).toBeVisible();
	await expect(save).toHaveCount(0);
	await expect(panel.getByRole('heading', { name: 'Layout review v2' })).toBeFocused();
});

test('a field nobody touched follows another producer, and a save sends only what changed', async ({
	page,
	playwright
}) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = await openMilestone(page, 'Layout review');
	const endBefore = (await card.getByLabel('Ends').textContent()) ?? '';

	// Another producer moves the end date.
	const other = await session(playwright, seed.lead_email);
	const id = await milestoneId(other, 'Layout review');
	const moved = await other.patch(`/api/projects/${seed.project_visible}/milestones/${id}`, {
		data: { planned_end: '2030-03-13' }
	});
	expect(moved.ok()).toBeTruthy();
	await other.dispose();
	expect(endBefore).not.toContain('13 Mar 2030');

	// Any save on the page reloads the data: the untouched End field follows.
	await (await writeNote(page, 'Reload trigger')).getByRole('button', { name: 'Save note' }).click();
	await expect(toast(page, 'Note saved')).toBeVisible();
	await expect(card.getByLabel('Ends')).toContainText('13 Mar 2030');

	// Renaming sends the name only: never the dates this page loaded earlier.
	await card.getByLabel('Name').fill('Layout review (final)');
	const [req] = await Promise.all([
		page.waitForRequest((r) => r.method() === 'PATCH' && r.url().includes(`/milestones/${id}`)),
		card.getByRole('button', { name: 'Save milestone' }).click()
	]);
	expect(Object.keys(req.postDataJSON())).toEqual(['name']);
	await expect(card.getByRole('heading', { name: 'Layout review (final)' })).toBeVisible();
	await expect(card.getByLabel('Ends')).toContainText('13 Mar 2030');
});

test('a status saves only when one is chosen, and a refusal shows the real status', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	let puts = 0;
	page.on('request', (r) => {
		if (r.method() === 'PUT' && r.url().endsWith('/status')) puts += 1;
	});
	const row = rowOf(page, 'Modelling');
	const status = row.getByLabel(/^Status of Modelling/);
	// Arrowing through the open list saves nothing.
	await status.focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('option', { name: 'Done' })).toBeVisible();
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('Escape');
	await page.waitForTimeout(300);
	expect(puts, 'moving in the list saves nothing').toBe(0);

	// A refusal (forced here) puts the list back to the status the milestone really has.
	await page.route('**/milestones/*/status', (route) =>
		route.fulfill({ status: 422, contentType: 'application/json', body: '{"error":"has_tasks"}' })
	);
	await status.click();
	await page.getByRole('option', { name: 'Done' }).click();
	await expect(row.getByRole('alert')).toContainText('split into tasks');
	await expect(status).toContainText('Not started');
	await page.unroute('**/milestones/*/status');

	await status.click();
	await page.getByRole('option', { name: 'In progress' }).click();
	await expect(toast(page, 'Modelling: in progress')).toBeVisible();
	await expect(status).toContainText('In progress');
	// It can be taken back.
	await toast(page, 'Modelling: in progress').getByRole('button', { name: 'Undo' }).click();
	await expect(status).toContainText('Not started');
});

test('the new-milestone kind the person chose survives a reload of the page data', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	const company = (await (await page.request.get('/api/companies')).json()).items[0].id;
	const made = await page.request.post('/api/projects', { data: { company_id: company, code: 'QA-KIND', name: 'Kind test' } });
	expect(made.status()).toBe(201);
	const { id } = await made.json();
	await open(page, `/projects/${id}`);
	await addMilestone(page, { name: 'Storyboard', kind: 'review', start: '2030-03-02', end: '2030-03-05' });
	await expect(rowOf(page, 'Storyboard')).toBeVisible();
	// With no final delivery yet a new form offers one by default…
	await page.getByRole('button', { name: 'Add milestone' }).click();
	const kind = newRow(page).getByLabel(/^Kind of /);
	await expect(kind).toContainText('Final delivery');
	// …but once the person picks a kind, reloads (any save, anyone's) never change it back.
	await pickOption(kind, 'Review');
	const other = await session(playwright, seed.lead_email);
	expect((await other.put(`/api/projects/${id}/note`, { data: { body: 'Reload trigger' } })).ok()).toBeTruthy();
	await other.dispose();
	await expect(page.getByText('Reload trigger')).toBeVisible();
	await expect(kind).toContainText('Review');
});

test('a project goes to the client that is typed, never to one that was there before', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');
	const client = page.getByRole('combobox', { name: 'Company', exact: true });
	await client.fill('Kestrel Films');
	await client.fill('Falcon Films');
	await page.getByLabel('Project name').fill('Right company');
	await pickDate(page.getByLabel('Delivery date'), '2030-03-29');
	const [req] = await Promise.all([
		page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/api/projects/draft')),
		page.getByRole('button', { name: 'Create project' }).click()
	]);
	expect(req.postDataJSON()).toMatchObject({ company: { name: 'Falcon Films' } });
	expect(req.postDataJSON().company.id).toBeUndefined();
	await expect(page.locator('header').getByText('Falcon Films')).toBeVisible();
});

test('the role dialog saves only when its button is pressed, never while arrowing', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	let patches = 0;
	page.on('request', (r) => {
		if (r.method() === 'PATCH' && r.url().includes('/api/admin/users/')) patches += 1;
	});
	await page.getByRole('button', { name: 'More for Arjun' }).click();
	await page.getByRole('menuitem', { name: 'Change role…' }).click();
	const change = page.getByRole('dialog', { name: 'Change role of Arjun' });
	const role = change.getByRole('combobox', { name: 'Role for Arjun' });
	// Arrowing through the open list grants nothing: it only moves the highlight.
	await role.focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('ArrowDown');
	await page.waitForTimeout(300);
	expect(patches, 'moving in the list saves nothing').toBe(0);
	await page.keyboard.press('Escape');
	expect(patches).toBe(0);
	// Picking Lead Artist (a raise) only chooses; the dialog's button asks, and nothing is sent before it is confirmed.
	await role.click();
	await page.getByRole('option', { name: 'Lead Artist', exact: true }).click();
	expect(patches, 'picking in the list saves nothing').toBe(0);
	await change.getByRole('button', { name: 'Change role' }).click();
	await expect(page.getByRole('dialog')).toContainText('Make Arjun a Lead Artist?');
	expect(patches).toBe(0);
	await page.getByRole('dialog').getByRole('button', { name: 'Make Lead Artist' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Arjun is now Lead Artist' })).toBeVisible();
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
	await open(page, '/settings/people');
	await expect(page.getByRole('heading', { name: 'Staff' })).toBeVisible();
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
	const row = (await openPeople(page)).getByTestId('project-person').filter({ hasText: 'Wanda Withdrawn' });
	await expect(row).toContainText('Invitation cancelled');
	await row.getByRole('button', { name: 'More for Wanda Withdrawn' }).click();
	await expect(page.getByRole('menuitem', { name: /^Cancel invitation/ })).toHaveCount(0);
	await expect(page.getByRole('menuitem', { name: 'Remove from project' })).toBeVisible();
});

test('an archived project is never among what waits or runs', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/plan/send`)).status()).toBe(200);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/archive`)).ok()).toBeTruthy();
	await open(page, '/?archived=1&filter=waiting');
	await expect(page.getByTestId('waiting')).toHaveCount(0);
	await expect(page.getByTestId('running').getByRole('link', { name: 'Alpha' })).toHaveCount(0);
	await expect(page.getByTestId('archived').getByRole('link', { name: 'Alpha' })).toBeVisible();
});

test('a holiday is added with Enter and kept by Save, and Remove then Save takes it back', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/calendar');
	await pickDate(page.getByLabel('Holiday date'), '2030-12-25');
	await page.getByLabel('Holiday name').fill('Christmas');
	await page.getByLabel('Holiday name').press('Enter');
	const holidays = async () => ((await (await page.request.get('/api/admin/calendar')).json()) as { holidays: { name: string }[] }).holidays;
	// Added to the page at once, but kept only by the one Save.
	await expect(page.getByTestId('holiday-row').filter({ hasText: 'Christmas' })).toBeVisible();
	await expect(page.getByLabel('Holiday name')).toHaveValue('');
	await expect(page.getByText('You have unsaved changes')).toBeVisible();
	expect(await holidays()).toEqual([]);
	await page.getByTestId('save-bar-button').click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Saved' }).first()).toBeVisible();
	expect((await holidays()).map((h) => h.name)).toEqual(['Christmas']);
	// Removing is the same: on the page now, saved with Save.
	await page.getByTestId('holiday-row').filter({ hasText: 'Christmas' }).getByRole('button').click();
	await page.getByRole('menuitem', { name: 'Remove' }).click();
	await expect(page.getByTestId('holiday-row')).toHaveCount(0);
	await page.getByTestId('save-bar-button').click();
	await expect.poll(async () => (await holidays()).length).toBe(0);
});

test('two quick calendar changes both arrive', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/calendar');
	await page.getByLabel('Saturday').uncheck();
	await page.getByLabel('Sunday').check();
	await page.getByTestId('save-bar-button').click();
	await expect.poll(async () => ((await (await page.request.get('/api/admin/calendar')).json()) as { weekdays: number[] }).weekdays).toEqual([1, 2, 3, 4, 5, 7]);
});

test('the same error twice is announced twice', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/clients');
	await page.getByRole('button', { name: 'Add company' }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Company name').fill('kestrel films');
	await dialog.getByRole('button', { name: 'Add company' }).click();
	const alert = dialog.getByRole('alert');
	await expect(alert).toContainText('already exists');
	await alert.evaluate((el) => ((el as HTMLElement).dataset.first = 'yes'));
	await dialog.getByRole('button', { name: 'Add company' }).click();
	await expect(alert).toContainText('already exists');
	// A fresh alert element: screen readers read it again.
	await expect(alert).not.toHaveAttribute('data-first', 'yes');
});

test('the role type switch is plain links, and status shapes are not read aloud', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/roles');
	await expect(page.getByRole('tablist')).toHaveCount(0);
	const nav = page.getByRole('navigation', { name: 'Role type' });
	await expect(nav.getByRole('link', { name: 'Studio' })).toHaveAttribute('aria-current', 'page');
	await expect(nav.getByRole('link', { name: 'Client' })).not.toHaveAttribute('aria-current', 'page');

	await open(page, `/projects/${seed.project_visible}`);
	// A status is a shape and a word: the shape is not read aloud.
	const status = rowOf(page, 'Layout review').locator('.status').first();
	await expect(status).toContainText('Not started');
	await expect(status.locator('svg').first()).toHaveAttribute('aria-hidden', 'true');
});

test('after adding a task, focus is where the next one is typed', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const panel = await openMilestone(page, 'Modelling');
	const field = panel.getByRole('textbox', { name: 'New task' });
	await field.fill('Base mesh');
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Task added')).toBeVisible();
	await expect(panel.getByTestId('task')).toHaveCount(1);
	await expect(field).toBeFocused();
	await expect(field).toHaveValue('');
});

test('after saving project details, focus is not at the top of the page', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const details = await openSettings(page);
	await details.getByLabel('Project name').fill('Alpha renamed');
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Project details saved')).toBeVisible();
	await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('the final delivery is never set to done by hand, and a refusal keeps the focus on the status', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const row = rowOf(page, 'Final delivery');
	const status = row.getByLabel(/^Status of Final delivery/);
	await status.click();
	// SPEC-1: only a release finishes the delivery, so Done is not offered.
	await expect(page.getByRole('option', { name: 'In progress' })).toBeVisible();
	await expect(page.getByRole('option', { name: 'Done' })).toHaveCount(0);
	// Any refusal will do: the server's answer is replaced.
	await page.route('**/milestones/*/status', (route) => route.fulfill({ status: 422, json: { error: 'delivery_by_release' } }));
	await page.getByRole('option', { name: 'In progress' }).click();
	await expect(row.getByRole('alert')).toContainText('done when the files are delivered');
	await expect(status).toContainText('Not started');
	await expect(status).toBeFocused();
});

test('closing a panel with typed text asks first, and two fast edits of one row both arrive', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const panel = await openMilestone(page, 'Modelling');
	await panel.getByLabel('Name').fill('Modelling, long name typed');
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Keep editing' }).click();
	await expect(panel.getByLabel('Name')).toHaveValue('Modelling, long name typed');
	// Another row asks too.
	await rowOf(page, 'Layout review').getByTestId('open-milestone').click();
	await page.getByRole('button', { name: 'Close without saving' }).click();
	await expect(panel.getByRole('heading', { name: 'Layout review' })).toBeVisible();
	await page.getByRole('button', { name: 'Close Layout review' }).click();

	await page.route('**/milestones/*/assignees', async (route) => {
		await new Promise((r) => setTimeout(r, 600));
		await route.continue();
	});
	const row = rowOf(page, 'Modelling');
	await pickPeople(page, row, 'Modelling', [/Arjun/]);
	await row.getByLabel(/^Status of Modelling/).click();
	await page.getByRole('option', { name: 'In progress' }).click();
	await expect(toast(page, 'People saved')).toBeVisible();
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(row).toContainText('Arjun');
	await expect(row).toContainText('In progress');
});
