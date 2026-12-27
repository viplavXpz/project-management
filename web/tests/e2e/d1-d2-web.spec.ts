// Round 2 of the 23 Dec audit, area 3: the web follows the rights each project gives (D1, D2), not
// the whole role's. Sameer (the built-in Artist) is on SCH-A, a colleague's project: the Lead's
// powers there are not his (B16, round 5): not its settings, not who shares, not the client's
// contact, nor inviting, recording for the client, sending the plan or archiving. On a project he
// is on only to QC a draft (a guest) he holds a freelancer's rights: the settings read-only.
//
// From web/:  npx playwright test d1-d2-web
import { expect, test } from '@playwright/test';
import { signInAs } from './review-helpers';
import { WEB } from './stack';
import { addMilestone, openPeople, rowOf } from './studio-helpers';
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

/** Settings lists the project's rules with no control: no Change, no field. */
async function readOnlySettings(page: import('@playwright/test').Page) {
	const settings = page.getByTestId('project-settings');
	await expect(settings).toBeVisible();
	for (const key of ['round_limit', 'share_by', 'qc_required']) await expect(settings.locator(`li[data-setting="${key}"]`)).toHaveAttribute('data-editable', 'false');
	await expect(settings.getByRole('button', { name: /^Change/ })).toHaveCount(0);
	await expect(settings.locator('input, select, textarea')).toHaveCount(0);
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
	// The project's details, who shares and the watermark are the Lead's (B16, B19). He reads the
	// rules (rounds, who shares, QC: why he has no Share button) with nothing to change (round 7, 5.5).
	await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
	await readOnlySettings(page);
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
	// He reads the rules and changes none of them; nor are the Lead's buttons there.
	await readOnlySettings(page);
	await expect(page.getByRole('button', { name: "Record the client's answer" })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Invite someone' })).toHaveCount(0);
	// The draft he checks is not his to share (a guest never shares, B3).
	const seen = (await (await page.request.get(`/api/projects/${project}/versions/${draft}`)).json()) as { may_share: boolean };
	expect(seen.may_share).toBe(false);
	expect((await page.request.post(`/api/projects/${project}/versions/${draft}/share`)).status()).toBe(404);
});

// Round 7 (5.1): keeping the dates is the team's (B19), so an assigned artist who does not lead
// presses Keep dates on the banner; moving them or asking the client stays the Lead's.
test('an_assigned_artist_keeps_the_dates_and_the_banner_goes', async ({ page }) => {
	const project = world.detail.project;
	// A review on SCH-A whose feedback is two working days late.
	const made = await page.request.post('/api/test/review-fixture', { data: { project_id: project, state: 'overdue', kind: 'image' } });
	expect(made.ok(), await made.text()).toBeTruthy();
	await signInAs(page, world.people.artist.email);
	const caps = await capsOn(page, project);
	expect(caps).toContain('milestone.edit');
	expect(caps).not.toContain('date_change.request');

	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	const banner = page.getByTestId('delay-suggestion').filter({ has: page.getByRole('heading', { name: /feedback on Review fixture is \d+ days? late$/ }) });
	await expect(banner).toBeVisible();
	await expect(banner.getByRole('button', { name: /^Move/ })).toHaveCount(0);
	await expect(banner.getByRole('button', { name: /^Ask / })).toHaveCount(0);
	await expect(banner.getByTestId('delay-keep-only')).toContainText(/moves the dates or asks /);
	await banner.getByRole('button', { name: 'Keep dates' }).click();
	await expect(page.getByText('The dates stay as they are.').first()).toBeVisible();
	await expect(banner).toHaveCount(0);
});

// Round 7 (5.4, owner B23): taking back the plan the client has is the Lead's. On SCH-A's sent
// plan Sameer adding a review step is told whom to ask, with no "withdraw plan" question, and
// nothing is added; the server refuses it too.
test('an_assigned_artist_is_told_to_ask_the_lead_before_changing_a_sent_plan', async ({ page }) => {
	const project = world.detail.project;
	await signInAs(page, world.people.admin.email);
	const sent = await page.request.post(`/api/projects/${project}/plan/send`);
	expect(sent.status(), await sent.text()).toBe(200);

	await signInAs(page, world.people.artist.email);
	expect(await capsOn(page, project)).not.toContain('plan.send');
	await page.goto(`/projects/${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	await addMilestone(page, { name: 'Colour review', kind: 'review', start: '2030-03-10', end: '2030-03-12' });
	await expect(page.getByText(/^Ask .+: this changes the plan the client has, so only they can save it\.$/).first()).toBeVisible();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(rowOf(page, 'Colour review')).toHaveCount(0);
	const made = await page.request.post(`/api/projects/${project}/milestones`, {
		data: { name: 'Colour review', kind: 'review', planned_start: '2030-03-10', planned_end: '2030-03-12' }
	});
	expect(made.status()).toBe(422);
	expect(((await made.json()) as { error: string }).error).toBe('plan_sent_lead_only');
});
