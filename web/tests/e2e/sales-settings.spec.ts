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
	await page.goto('/sales/settings/team');
	await hydrated(page);
	const team = page.getByTestId('team-settings');
	await expect(team).toBeVisible();
	await expect(team.getByRole('combobox')).toHaveCount(0);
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
	await page.goto('/sales/settings/statuses');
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
	await page.goto('/sales/settings/statuses');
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
	await page.goto('/sales/settings/day');
	await hydrated(page);
	await expect(page.getByTestId('settings-save')).toHaveCount(1);
	await page.getByTestId('later-today-hours').fill('2');
	await page.getByTestId('day-max-tries').fill('4');
	await page.getByTestId('settings-save').click();
	await expect(page.getByText('Day settings saved')).toBeVisible();
	await expect(page.getByText('Follow-up settings saved')).toBeVisible();
});
