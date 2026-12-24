// Round 2 of the 23 Dec audit, area 3: the web follows the rights each project gives (D1, D2), not
// the whole role's. Sameer (the built-in Artist) is on SCH-A, a colleague's project: he changes its
// details but not who shares, nor the client's contact. On a project he is on only to QC a draft
// (a guest) he holds a freelancer's rights: no settings, no inviting, no recording for the client.
//
// From web/:  npx playwright test d1-d2-web
import { expect, test } from '@playwright/test';
import { signInAs } from './review-helpers';
import { WEB } from './stack';
import { openPeople } from './studio-helpers';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });

let world: UxWorld;

test.beforeEach(async ({ request }) => {
	world = await uxWorld(request);
});

async function capsOn(page: import('@playwright/test').Page, project: string): Promise<string[]> {
	const me = (await (await page.request.get('/api/me')).json()) as { project_caps: Record<string, string[]> };
	return me.project_caps[project] ?? [];
}

test('an_artist_on_a_colleagues_project_sees_no_leads_buttons', async ({ page }) => {
	const project = world.detail.project;
	await signInAs(page, world.people.artist.email);
	expect(await capsOn(page, project)).not.toContain('version.share');

	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	const settings = page.getByTestId('project-settings');
	// The project's details are his to change; who shares is the Lead's.
	await expect(settings.locator('[data-setting="round_limit"]')).toHaveAttribute('data-editable', 'true');
	await expect(settings.locator('[data-setting="share_by"]')).toHaveAttribute('data-editable', 'false');

	// The client's contact leads the project: only the Lead changes it (3.1).
	const people = await openPeople(page);
	const contact = people.getByTestId('contact-setting');
	await expect(contact.getByTestId('contact-lead-only')).toBeVisible();
	await expect(contact.getByRole('button', { name: /change Client contact$/ })).toHaveCount(0);
	const put = await page.request.put(`/api/projects/${project}/contact`, { data: { user_id: world.people.artist.id } });
	expect(put.status()).toBe(404);
});

test('a_qc_guest_holds_a_freelancers_rights_on_the_page', async ({ page }) => {
	const { project_id: project, version_id: shared } = world.detail.review_room;
	// The Admin makes a draft on the review room's milestone and asks Sameer, who is not on the
	// project, to check it: that makes him a guest there.
	await signInAs(page, world.people.admin.email);
	const milestone = ((await (await page.request.get(`/api/projects/${project}/versions/${shared}`)).json()) as { milestone_id: string }).milestone_id;
	const made = await page.request.post(`/api/projects/${project}/versions`, { data: { milestone_id: milestone, kind: 'review' } });
	expect(made.status(), await made.text()).toBe(201);
	const draft = ((await made.json()) as { id: string }).id;
	const file = await page.request.post('/api/test/media-fixture', {
		data: { project_id: project, version_id: draft, fixture: 'image', slot_name: 'Still 07' }
	});
	expect(file.ok(), await file.text()).toBeTruthy();
	const asked = await page.request.post(`/api/projects/${project}/versions/${draft}/qc`, { data: { checker: world.people.artist.id } });
	expect(asked.status(), await asked.text()).toBe(201);

	await signInAs(page, world.people.artist.email);
	const caps = await capsOn(page, project);
	expect(caps).toContain('version.upload');
	for (const cap of ['version.share', 'client.invite', 'client_decision.record', 'project.edit', 'milestone.edit']) expect(caps).not.toContain(cap);

	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
	// Nothing of the settings is his, so the part is not there; nor are the Lead's buttons.
	await expect(page.getByTestId('project-settings')).toHaveCount(0);
	await expect(page.getByRole('button', { name: "Record the client's answer" })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Invite someone' })).toHaveCount(0);
	// The draft he checks: no Share for him (a guest never shares, B3).
	await page.goto(`/projects/${project}/versions/${draft}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('review-actions')).toBeVisible();
	await expect(page.getByTestId('review-actions').getByRole('button', { name: /^Share/ })).toHaveCount(0);
});
