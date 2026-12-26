// Round 2 of the 23 Dec audit, area 3: the web follows the rights each project gives (D1, D2), not
// the whole role's. Sameer (the built-in Artist) is on SCH-A, a colleague's project: the Lead's
// powers there are not his (B16, round 5): not its settings, not who shares, not the client's
// contact, nor inviting, recording for the client, sending the plan or archiving. On a project he
// is on only to QC a draft (a guest) he holds a freelancer's rights: no settings at all.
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
	const caps = await capsOn(page, project);
	for (const cap of ['version.share', 'project.edit', 'project.archive', 'plan.send', 'client_decision.record', 'client.invite']) {
		expect(caps).not.toContain(cap);
	}
	// His day-to-day work stays: drafts, comments, tasks.
	for (const cap of ['version.upload', 'comment.create', 'task.edit']) expect(caps).toContain(cap);

	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	const settings = page.getByTestId('project-settings');
	// The project's details and who shares are the Lead's (B16).
	await expect(settings.locator('[data-setting="round_limit"]')).toHaveAttribute('data-editable', 'false');
	await expect(settings.locator('[data-setting="share_by"]')).toHaveAttribute('data-editable', 'false');
	const patch = await page.request.patch(`/api/projects/${project}`, { data: { round_limit: 3 } });
	expect(patch.status()).toBe(404);

	// The client's contact leads the project: only the Lead changes it (3.1).
	const people = await openPeople(page);
	const contact = people.getByTestId('contact-setting');
	await expect(contact.getByTestId('contact-lead-only')).toBeVisible();
	await expect(contact.getByRole('button', { name: /change Client contact$/ })).toHaveCount(0);
	const put = await page.request.put(`/api/projects/${project}/contact`, { data: { user_id: world.people.artist.id } });
	expect(put.status()).toBe(404);
});

// Round 6 (tc 16, 7.2): on the Team page only the Lead may take a colleague off (B16), and an artist
// who does not lead is told who does, where the client's people would be.
test('only_the_lead_is_offered_to_take_studio_people_off', async ({ page }) => {
	const project = world.detail.project;
	await signInAs(page, world.people.artist.email);
	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	let people = await openPeople(page);
	const rows = people.getByTestId('studio-person');
	await expect(rows.first()).toBeVisible();
	// The rows' own menus (the page head keeps its "More for Lumen film").
	await expect(rows.getByRole('button', { name: /^More for / })).toHaveCount(0);
	await expect(people.getByTestId('project-lead-line')).toContainText('handles the client');

	// The Lead Artist leads every project: "More for …" on the assigned artist's row, and no line.
	await signInAs(page, world.people.lead_artist.email);
	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	people = await openPeople(page);
	const sameer = people.getByTestId('studio-person').filter({ hasText: world.people.artist.name });
	await expect(sameer.getByRole('button', { name: `More for ${world.people.artist.name}` })).toBeVisible();
	await expect(people.getByTestId('project-lead-line')).toHaveCount(0);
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
	// The draft he checks is not his to share (a guest never shares, B3).
	const seen = (await (await page.request.get(`/api/projects/${project}/versions/${draft}`)).json()) as { may_share: boolean };
	expect(seen.may_share).toBe(false);
	expect((await page.request.post(`/api/projects/${project}/versions/${draft}/share`)).status()).toBe(404);
});
