// Settings > Clients: a client company with two projects of the same name. The panel's People
// part listed projects keyed by their name, so two of one name broke the panel ("each_key_duplicate").
// The ux-world's Kestrel Films has two projects called Alpha and two called Beta.
//
// From web/:  npx playwright test clients-same-name
import { expect, test } from '@playwright/test';
import { signInAs } from './review-helpers';
import { WEB } from './stack';
import { uxWorld } from './ux-world';

test.use({ baseURL: WEB });

test('a client with two projects of one name opens its panel without an error', async ({ page, request }) => {
	const world = await uxWorld(request);
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	page.on('console', (m) => {
		if (m.type() === 'error') errors.push(m.text());
	});

	await signInAs(page, world.people.admin.email);
	await page.goto('/settings/clients');
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('company-row').filter({ hasText: 'Kestrel Films' }).click();

	const projects = page.getByTestId('company-projects');
	await expect(projects).toBeVisible();
	// The fixture's point: one name, more than one project.
	expect(await projects.getByRole('link', { name: 'Alpha', exact: true }).count()).toBeGreaterThan(1);
	// The People part has read every project (a list of people, or the sentence that there are none).
	await expect(
		page.getByTestId('company-people').first().or(page.getByText('No client people yet. Invite them from a project.'))
	).toBeVisible();

	expect(errors.filter((e) => /each_key_duplicate|duplicate key/i.test(e))).toEqual([]);
});
