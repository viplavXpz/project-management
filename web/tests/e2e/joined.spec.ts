/**
 * Where the five redesigned slices meet: an upload from the review room, the double-booking opened
 * from the studio home, a client with one running project among archived ones, and dates that moved
 * on My work (said on every device, not only where they were last seen).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { reviewFixture, seed, signInAs } from './review-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

const ready = (page: import('@playwright/test').Page) => page.locator('html[data-hydrated]').waitFor();

test('a_draft_takes_files_in_the_review_room_and_asks_what_they_fix', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	await signInAs(page, f.lead.email);
	const made = await page.request.post(`/api/projects/${f.project_id}/versions`, {
		data: { milestone_id: f.milestone_id, kind: 'review', copy_items_from: f.version_id }
	});
	expect(made.status()).toBe(201);
	await page.goto(`/projects/${f.project_id}/versions/${(await made.json()).id}`);
	await ready(page);
	const chooser = page.waitForEvent('filechooser');
	// A draft's bar has Send for QC and Share (one main button at a time); "Add files" is in "...".
	const bar = page.getByTestId('review-actions');
	await bar.getByRole('button', { name: 'More for Review' }).click();
	await page.getByRole('menuitem', { name: 'Add files' }).click();
	await (await chooser).setFiles({ name: 'still_by_arjun.jpg', mimeType: 'image/jpeg', buffer: Buffer.from('x') });
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet.getByRole('group', { name: 'Which comments does this fix?' }).getByRole('checkbox')).toHaveCount(3);
	// Nothing was marked Done, so nothing is claimed.
	await expect(sheet.getByRole('checkbox', { checked: true })).toHaveCount(0);
	await expect(sheet.getByTestId('add-files-start')).toHaveText('Add Draft 2, 0 of 3 fixed');
	await sheet.getByRole('button', { name: 'Cancel' }).click();
	await expect(sheet).toHaveCount(0);
});

test('fix_on_the_home_opens_the_double_booking', async ({ page, request }) => {
	const s = await seed(request);
	await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	await signInAs(page, s.lead_email);
	await page.goto('/');
	await ready(page);
	await page.locator('[data-kind="double_booking"]').getByRole('link', { name: /^Reassign/ }).click();
	await expect(page).toHaveURL(/\/schedule/);
	const jobs = page.getByTestId('clash-jobs');
	await expect(jobs).toBeVisible();
	await expect(page.getByRole('dialog', { name: /^Meera: \d+ at once/ })).toBeVisible();
	await expect(jobs.getByTestId('give-job').first()).toBeVisible();
	// Closed, it stays closed: the address no longer asks for it.
	await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
	await expect(page).not.toHaveURL(/clash=/);
});

test('a_client_with_one_running_project_is_not_led_in_a_circle', async ({ page, request }) => {
	await seed(request);
	const fx = await (await request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'small' } })).json();
	await signInAs(page, fx.client_lead_email);
	const mine: { id: string; name: string }[] = await (await page.request.get('/api/projects')).json();
	expect(mine.length).toBeGreaterThan(1);
	await page.goto(`/projects/${fx.projects.alpha}`);
	await expect(page.getByRole('link', { name: 'Back to Your projects', exact: true })).toBeVisible();
	await signInAs(page, fx.lead_email);
	for (const p of mine.filter((x) => x.id !== fx.projects.alpha)) {
		expect((await page.request.post(`/api/projects/${p.id}/archive`)).ok()).toBeTruthy();
	}
	await signInAs(page, fx.client_lead_email);
	await page.goto(`/projects/${fx.projects.alpha}`);
	await ready(page);
	await expect(page.getByRole('link', { name: 'Back to Your projects', exact: true })).toHaveCount(0);
	// From an archived one the way back is the running one, by its name.
	await page.goto(`/projects/${fx.projects.beta}`);
	await page.getByRole('link', { name: 'Back to Alpha', exact: true }).click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.projects.alpha}$`));
});

test('moved_dates_are_said_on_a_device_that_never_saw_the_old_ones', async ({ page, request }) => {
	const s = await seed(request);
	await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	const w = await (await request.post(`${API}/api/test/my-work-fixture`)).json();
	const id = w.milestones.concept_boards as string;
	await signInAs(page, s.lead_email);
	const list: { id: string; name: string; kind: string; planned_start: string; planned_end: string }[] = await (
		await page.request.get(`/api/projects/${w.project}/milestones`)
	).json();
	const m = list.find((x) => x.id === id)!;
	const later = (d: string) => new Date(Date.parse(d) + 3 * 86_400_000).toISOString().slice(0, 10);
	const put = await page.request.patch(`/api/projects/${w.project}/milestones/${id}`, {
		data: { name: m.name, kind: m.kind, planned_start: later(m.planned_start), planned_end: later(m.planned_end) }
	});
	expect(put.ok(), await put.text()).toBeTruthy();
	// A clean browser: nothing about this work was ever shown here.
	await signInAs(page, w.artist_email);
	await page.goto('/my-work');
	await expect(page.locator(`[data-work-item="${id}"]`).getByTestId('moved-dates')).toHaveText(/^Moved from /);
});

test('check_and_share_on_the_home_opens_the_room_with_share_in_it', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	const made = await page.request.post(`/api/projects/${f.project_id}/versions`, { data: { milestone_id: f.milestone_id, kind: 'review' } });
	const draft = (await made.json()).id as string;
	const item = await page.request.post('/api/test/media-fixture', {
		data: { project_id: f.project_id, version_id: draft, fixture: 'image', slot_name: 'New still' }
	});
	expect(item.ok()).toBeTruthy();
	await page.goto('/');
	await ready(page);
	await page.locator('[data-kind="version_ready_to_share"]').getByRole('link', { name: /^Check and share/ }).click();
	await expect(page).toHaveURL(new RegExp(`/versions/${draft}$`));
	await page.getByTestId('share').click();
	await page.getByTestId('share-confirm').click();
	await expect(page.getByTestId('review-actions')).toContainText('With ');
	await expect(page.getByTestId('share')).toHaveCount(0);
});

test('visible_words_are_in_the_names_and_nobody_asks_without_the_right', async ({ page, request }) => {
	// Many page loads, two axe scans and three sign-ins in one test: on the dev server's cold first
	// visits it ran into the 60 s budget while waiting for the network to settle.
	test.slow();
	await seed(request);
	const fx = await (await request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'small' } })).json();
	const f = await reviewFixture(request, { state: 'assigned', kind: 'image' });
	const names = async (what: string) => {
		const r = await new AxeBuilder({ page }).withTags(['wcag21a']).analyze();
		expect(r.violations.map((v) => `${what}: ${v.id} ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
	};
	await signInAs(page, fx.lead_email);
	await page.goto(`/projects/${fx.projects.alpha}`);
	await ready(page);
	await expect(page.getByTestId('project-tab-team')).toBeVisible();
	await expect(page.getByRole('button', { name: /^People: / })).toHaveCount(0);
	await names('studio project');
	await signInAs(page, f.client_lead!.email);
	await page.goto(`/projects/${f.project_id}`);
	// The still is a picture the browser loads: the in-memory store's `memory://` links never load
	// (Still then shows nothing and the page keeps the plain link to the version), so that store
	// checks the link and only the Garage store checks the picture. Still.svelte and the client
	// page are unchanged by the redesign; this test never ran on the in-memory store before.
	const version = await (await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}`)).json();
	const manifest = await (await page.request.get(`/api/projects/${f.project_id}/files/${version.items[0].file.id}/media`)).json();
	const loads = /^https?:/.test(manifest.sources[0].url);
	const open = loads ? page.getByTestId('project-still') : page.getByRole('link', { name: /^Review fixture, Version \d+/ });
	await expect(open).toBeVisible();
	await names('client project');
	await open.click();
	await expect(page).toHaveURL(/[/]versions[/]/);

	// An artist may not read the client's people: the pages do not ask for them.
	const refused: string[] = [];
	page.on('response', (r) => {
		if (r.status() >= 400) refused.push(`${r.status()} ${new URL(r.url()).pathname}`);
	});
	await signInAs(page, f.artists[0].email);
	for (const path of ['', '/versions', '/files']) {
		await page.goto(`/projects/${f.project_id}${path}`);
		await ready(page);
		// A version's picture on the in-memory store is a `memory://` link the browser never finishes
		// (see above), so the network is never idle there: wait for the page's own reads instead.
		if (loads) await page.waitForLoadState('networkidle');
		else {
			await page.waitForLoadState('load');
			await page.waitForTimeout(1_500);
		}
	}
	expect(refused).toEqual([]);
});
