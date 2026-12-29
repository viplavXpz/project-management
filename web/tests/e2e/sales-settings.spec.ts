/**
 * Sales settings (Part 4) and the statuses editor (Part 2): Settings > Team (Takes leads) and
 * the statuses list (code, delete with "Move its N people to…"). Not run by the author.
 */
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

test('Settings > Team: an Admin takes leads on and off; roles are not changed here', async ({ page, request }) => {
	const f = await salesFixture(request);
	expect(f.lead.email).toBeTruthy();
	await signInAs(page, 'asha@xperie.nz');
	await page.goto('/settings/sales/team');
	await hydrated(page);
	const team = page.getByTestId('team-settings');
	await expect(team).toBeVisible();
	await expect(team.getByRole('combobox')).toHaveCount(0);
	// An Admin who does not take leads is under "Others in the studio", folded away.
	await team.getByRole('button', { name: /Others in the studio/ }).click();
	const row = team.getByTestId('team-row').filter({ hasText: 'Asha' });
	const takes = row.getByTestId('takes-leads');
	await expect(takes).not.toBeChecked();
	await takes.check();
	await expect(page.getByText(/takes leads now/)).toBeVisible();
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('team-row').filter({ hasText: 'Asha' }).getByTestId('takes-leads')).toBeChecked();
	await page.getByTestId('team-row').filter({ hasText: 'Asha' }).getByTestId('takes-leads').uncheck();
	await expect(page.getByText(/no longer takes leads/)).toBeVisible();
	// `move_leads_first` needs an Admin who owns open leads; the seed has none, so the refusal
	// ("Move their leads first, on Sales > Team") is covered by the API tests.
});

test('Statuses: add one, change its code, delete it and move its people', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/statuses');
	await hydrated(page);
	await page.getByTestId('new-status-add').click();
	const dialog = page.getByRole('dialog', { name: 'Add a status' });
	await dialog.getByTestId('new-status-name').fill('Warm lead');
	await expect(dialog.getByTestId('status-code')).toHaveValue('WL');
	await dialog.getByTestId('status-panel-done').click();
	const row = page.getByTestId('status-row-WL');
	await expect(row).toContainText('Warm lead');

	// Change the shown code: the key stays, the row shows the new code.
	await row.getByRole('button', { name: 'More for Warm lead' }).click();
	await page.getByRole('menuitem', { name: 'Edit…' }).click();
	const edit = page.getByRole('dialog', { name: 'Edit Warm lead' });
	await edit.getByTestId('status-code').fill('WRM');
	await edit.getByTestId('status-panel-done').click();
	await expect(row).toContainText('WRM');

	// A rep puts someone on it; deleting it asks where its people go.
	const person = f.people.find((p) => p.owner_id === f.rep_a.id)!;
	await signInAs(page, f.rep_a.email);
	const set = await page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'WL' } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/statuses');
	await hydrated(page);
	await page.getByTestId('status-row-WL').getByRole('button', { name: 'More for Warm lead' }).click();
	await page.getByRole('menuitem', { name: 'Delete…' }).click();
	const del = page.getByRole('dialog', { name: 'Delete Warm lead?' });
	await expect(del).toContainText('Move its 1 person to…');
	await pickOption(del.getByTestId('status-move-to'), /./);
	await del.getByTestId('status-delete-confirm').click();
	await expect(page.getByTestId('status-row-WL')).toHaveCount(0);

	// The tool's own statuses have no Delete.
	await page.getByTestId('status-row-NR').getByRole('button', { name: /^More for / }).click();
	await expect(page.getByRole('menuitem', { name: 'Delete…' })).toHaveCount(0);
});

test('The day has one Save for both forms', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	await expect(page.getByTestId('settings-save-bar-button')).toHaveCount(1);
	await page.getByTestId('later-today-hours').fill('2');
	await page.getByTestId('day-max-tries').fill('4');
	await page.getByTestId('settings-save-bar-button').click();
	await expect(page.getByText('Day settings saved')).toBeVisible();
	await expect(page.getByText('Follow-up settings saved')).toBeVisible();
});

test('the sales manager switches retries off and it stays off', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	const retries = page.getByRole('switch', { name: 'Retries (Try again)' });
	await expect(retries).toBeChecked();
	await retries.uncheck();
	await expect(page.getByText(/^Off: no Try again\./)).toBeVisible();
	// Off: the retry fields fold away, and only the switch shows.
	await expect(page.getByTestId('day-max-tries')).toHaveCount(0);
	await expect(page.getByTestId('day-gap')).toHaveCount(0);
	await page.getByTestId('settings-save-bar-button').click();
	await expect(page.getByText('Day settings saved')).toBeVisible();
	await page.reload();
	await hydrated(page);
	await expect(page.getByRole('switch', { name: 'Retries (Try again)' })).not.toBeChecked();
});

// ---- P4: the sales settings pages name themselves, say their numbers in words and show their
// templates as rows (UI review findings 10-13) ----

test('each Sales settings page names itself in its h1', async ({ page, request }) => {
	// Eight pages in a row, each compiled on first visit by the dev server: more than the usual minute.
	test.setTimeout(240_000);
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	for (const [slug, title] of [
		['statuses', 'Statuses'],
		['day', 'The day'],
		['team', 'Sales team'],
		['calling', 'Calling'],
		['whatsapp', 'WhatsApp'],
		['email', 'Email templates'],
		['reminders', 'Meeting reminders'],
		['board', 'Flags and warnings'],
		['reasons', 'Waiting for']
	] as const) {
		await page.goto(`/settings/sales/${slug}`);
		await hydrated(page);
		await expect(page.getByRole('heading', { level: 1 })).toHaveText(title);
		// One heading of that name, not the section repeating it.
		await expect(page.getByRole('heading', { name: title, exact: true })).toHaveCount(1);
	}
});

test('Flags and warnings (was Team board): each rule is a row (label and hint left, number box right), and the saved numbers are the same', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/board');
	await hydrated(page);
	const pickup = page.getByTestId('rule-pickup');
	await expect(pickup).toContainText('Pick-up rate below');
	await expect(pickup).toContainText('Measured over the last');
	await expect(pickup).toContainText('Once they have made at least');
	await expect(page.getByTestId('rule-late')).toContainText('Flag a rep with more than');
	await expect(page.getByTestId('rule-fresh')).toContainText('Warn when fresh leads cover fewer than');
	// The defaults: 50 %, 3 days, 60 dials; 5 late; 3 days of fresh leads.
	await expect(page.getByTestId('board-pickup-percent')).toHaveValue('50');
	await expect(page.getByTestId('board-pickup-days')).toHaveValue('3');
	await expect(page.getByTestId('board-pickup-dials')).toHaveValue('60');
	await expect(page.getByTestId('board-late')).toHaveValue('5');
	await page.getByTestId('board-pickup-percent').fill('40');
	await page.getByTestId('board-pickup-days').fill('4');
	await page.getByTestId('board-pickup-dials').fill('80');
	await page.getByTestId('board-late').fill('7');
	await page.getByTestId('board-fresh').fill('6');
	await page.getByRole('button', { name: 'Save' }).click();
	await expect(page.getByText('Flags and warnings saved')).toBeVisible();
	const saved = (await (await page.request.get('/api/sales/settings/lead')).json()) as { board: Record<string, number> };
	expect(saved.board).toMatchObject({ pickup_ratio: 0.4, pickup_days: 4, pickup_min_dials: 80, late_follow_ups: 7, fresh_days: 6 });
	// The same numbers come back through the controls.
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('board-pickup-percent')).toHaveValue('40');
	await expect(page.getByTestId('board-fresh')).toHaveValue('6');
});

test('Calling: the units are inside the boxes and the saved numbers are the same', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/calling');
	await hydrated(page);
	// UX 1.2: a list page; the ring times and recordings are edited in a dialog whose Save saves them.
	await page.getByTestId('calling-ring-change').click();
	const box = (id: string) => page.getByTestId(id).locator('xpath=..');
	await expect(box('calling-ring-owner')).toContainText('seconds');
	await expect(box('calling-ring-other')).toContainText('seconds');
	await expect(box('calling-retention')).toContainText(/months?/);
	await expect(box('calling-ring-others')).toContainText(/reps?/);
	// The labels no longer carry the unit.
	await expect(page.getByLabel("The lead's rep rings for", { exact: true })).toHaveCount(1);
	// The unit sits inside the box's edge, after its number.
	const outer = (await box('calling-ring-owner').boundingBox())!;
	const input = (await page.getByTestId('calling-ring-owner').boundingBox())!;
	const unit = (await box('calling-ring-owner').locator('.unit').boundingBox())!;
	expect(unit.x).toBeGreaterThanOrEqual(input.x + input.width - 1);
	expect(unit.x + unit.width).toBeLessThanOrEqual(outer.x + outer.width);
	await page.getByTestId('calling-ring-owner').fill('20');
	await page.getByTestId('calling-ring-other').fill('15');
	await page.getByTestId('calling-ring-others').fill('2');
	await page.getByTestId('calling-retention').fill('18');
	await page.getByTestId('calling-ring-save').click();
	await expect(page.getByRole('dialog', { name: 'Ring times and recordings' })).toBeHidden();
	await expect(page.getByText('Saved', { exact: true }).first()).toBeVisible();
	const saved = (await (await page.request.get('/api/sales/settings/calling')).json()) as { retention_months: number; ring: { owner_seconds: number; other_seconds: number; others: number } };
	expect(saved.ring).toMatchObject({ owner_seconds: 20, other_seconds: 15, others: 2 });
	expect(saved.retention_months).toBe(18);
});

test('The day: the working hours are as wide as the form on a phone', async ({ page, request }) => {
	const f = await salesFixture(request);
	await page.setViewportSize({ width: 390, height: 844 });
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/day');
	await hydrated(page);
	const form = (await page.getByRole('form', { name: 'Retry rule and working hours' }).boundingBox())!;
	for (const id of ['day-start', 'day-end']) {
		const b = (await page.getByTestId(id).boundingBox())!;
		expect(Math.round(b.width), id).toBeGreaterThanOrEqual(Math.round(form.width) - 2);
	}
});

test('WhatsApp: a template is a row with its language by name, and its edit panel saves the same fields', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/whatsapp');
	await hydrated(page);
	await page.getByTestId('wa-add').click();
	const panel = page.getByTestId('wa-panel');
	await expect(panel).toBeVisible();
	await panel.getByTestId('wa-name').fill('intro_hindi');
	await pickOption(panel.getByTestId('wa-language'), 'Hindi');
	await panel.getByTestId('wa-label').fill('Intro in Hindi');
	// The words are a chip editor now (UX 2.3), named by its field.
	await panel.getByTestId('wa-preview').fill('Namaste');
	await panel.getByRole('button', { name: 'Add a field' }).click();
	await panel.getByTestId('wa-settings-save').click();
	await expect(page.getByText('Saved', { exact: true })).toBeVisible();
	const row = page.getByTestId('wa-template-row').filter({ hasText: 'Intro in Hindi' });
	await expect(row).toContainText('Hindi');
	// An offered template carries no tag: only the exception ("Not offered") is marked.
	await expect(row).not.toContainText('Not offered');
	const saved = (await (await page.request.get('/api/sales/whatsapp/templates')).json()) as { templates: { name: string; language: string; label: string; params: string[]; active: boolean }[] };
	expect(saved.templates.find((t) => t.name === 'intro_hindi')).toMatchObject({ language: 'hi', label: 'Intro in Hindi', params: ['first_name'], active: true });
	// Turning "The team can send it" off in the panel changes the row.
	await row.getByRole('button', { name: 'Intro in Hindi', exact: true }).click();
	await panel.getByRole('switch', { name: 'The team can send it' }).uncheck();
	await panel.getByTestId('wa-settings-save').click();
	await expect(row).toContainText('Not offered');
});

test('Email templates: Insert writes the codes at the cursor and the preview is filled for a sample person', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	// UX 1.2 and 2.3: a list page; a template is edited in a panel beside the list, its codes are
	// chips in the subject and message, and its own "Save template" saves it at once.
	await page.getByTestId('email-add').click();
	const panel = page.getByTestId('email-panel');
	await panel.getByTestId('email-name').fill('Hello film');
	const subject = panel.getByTestId('email-subject');
	const body = panel.getByTestId('email-body');
	await subject.fill('Films for ');
	await body.fill('Hi ,');
	// The caret in the Message after "Hi ".
	await body.evaluate((el) => {
		const text = el.firstChild!;
		const range = document.createRange();
		range.setStart(text, 3);
		range.collapse(true);
		el.focus();
		const sel = window.getSelection()!;
		sel.removeAllRanges();
		sel.addRange(range);
	});
	await panel.getByTestId('insert-first-name').click();
	// Then the subject's own caret: the end.
	await subject.click();
	await page.keyboard.press('End');
	await panel.getByTestId('insert-company').click();
	await body.click();
	await page.keyboard.press('Control+End');
	await panel.getByTestId('insert-my-name').click();
	const preview = panel.getByTestId('email-preview');
	await expect(preview).toContainText('Preview for Anita at Brightleaf Appliances, from');
	await expect(preview).toContainText('Films for Brightleaf Appliances');
	await expect(preview).toContainText('Hi Anita,');
	await panel.getByTestId('templates-save').click();
	await expect(page.getByText('Saved', { exact: true }).first()).toBeVisible();
	const saved = (await (await page.request.get('/api/sales/email/templates')).json()) as { name: string; subject: string; body: string }[];
	expect(saved.find((t) => t.name === 'Hello film')).toMatchObject({ subject: 'Films for {{company}}', body: 'Hi {{first_name|there}},{{rep_name}}' });
});

test('Email templates: every code is a chip, and a code with no fallback is flagged', async ({ page, request }) => {
	const f = await salesFixture(request);
	await signInAs(page, f.lead.email);
	await page.goto('/settings/sales/email');
	await hydrated(page);
	await page.getByTestId('email-add').click();
	const panel = page.getByTestId('email-panel');
	const body = panel.getByTestId('email-body');
	await body.click();
	for (const chip of ['insert-last-name', 'insert-job-title', 'insert-follow-up-date', 'insert-meeting-time', 'insert-my-job-title', 'insert-my-phone']) {
		await panel.getByTestId(chip).click();
	}
	// Each shows by its plain name, not as braces.
	for (const name of ['Last name', 'Job title', 'Follow-up date', 'Meeting time', 'My job title', 'My phone']) {
		await expect(body.locator('.code-chip', { hasText: new RegExp(`^${name}$`) })).toHaveCount(1);
	}
	// None of them has a fallback: the editor says so, and the preview is filled for the sample person.
	await expect(panel.getByTestId('email-no-fallback')).toContainText('No fallback for Last name, Job title, Follow-up date, Meeting time, My job title, My phone');
	const preview = panel.getByTestId('email-preview');
	await expect(preview).toContainText('Rao');
	await expect(preview).toContainText('Fri 18 Dec');
	await expect(preview).toContainText('3:00 pm');
	await expect(preview).toContainText('+91 98765 43210');
	// The eighteen chips are all there (three meeting codes added 22 Dec).
	await expect(panel.getByRole('group', { name: /Insert into/ }).getByRole('button')).toHaveCount(18);
});
