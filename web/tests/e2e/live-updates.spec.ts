/**
 * Plan 7 S6: live updates over server-sent events. Two browser contexts: one person changes
 * something, the other sees it without reloading (a marker on `window` proves no reload).
 * Written by the slice, run once by the gate's verification pass (G1).
 */
import { expect, test, type Browser, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { openReview, reviewFixture, seed, signInAs } from './review-helpers';

test.use({ baseURL: WEB, channel: 'chrome' });
// A cold dev server loads a page in about a minute on a busy machine; the tests run on a stream, not on speed.
test.describe.configure({ timeout: 180_000 });

test.beforeEach(async ({ request }) => {
	await seed(request);
});

/** A second signed-in page in its own context (its own cookies). */
async function other(browser: Browser, email: string): Promise<Page> {
	const ctx = await browser.newContext({ baseURL: WEB });
	const page = await ctx.newPage();
	await signInAs(page, email);
	return page;
}

/** Mark the page, so a reload would show (the marker is gone after one). */
async function mark(page: Page) {
	await page.evaluate(() => ((window as unknown as { __live: number }).__live = 1));
}

async function notReloaded(page: Page) {
	expect(await page.evaluate(() => (window as unknown as { __live?: number }).__live)).toBe(1);
}

/** Wait until the tab's live stream said hello (its request answered 200). It is started before the page opens, so the limit also covers a
 * cold dev server compiling the page. */
async function liveOpen(page: Page) {
	await page.waitForResponse((r) => r.url().includes('/api/live') && r.status() === 200, { timeout: 60_000 });
}

test('client_sees_new_version_without_reload', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const lead = await other(browser, f.lead.email);
	// Start from the version not shared.
	expect((await lead.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/unshare`)).ok()).toBeTruthy();

	await signInAs(page, f.client_lead!.email);
	const opened = liveOpen(page);
	await page.goto(`/projects/${f.project_id}/versions`);
	await page.locator('html[data-hydrated]').waitFor();
	await opened;
	await mark(page);
	await expect(page.getByText(`Version ${f.client_number}`, { exact: false })).toHaveCount(0);

	expect((await lead.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/share`)).ok()).toBeTruthy();
	await expect(page.getByText(`Version ${f.client_number}`, { exact: false }).first()).toBeVisible({ timeout: 5_000 });
	await notReloaded(page);
});

test('studio_sees_sent_feedback_live', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.lead.email);
	const opened = liveOpen(page);
	await openReview(page, f);
	await opened;
	await mark(page);
	await expect(page.getByTestId('comment-card')).toHaveCount(0);

	// The client lead sends the drafts (not the held-back one).
	const client = await other(browser, f.client_lead!.email);
	const drafts = (f.drafts ?? []).filter((d) => d !== f.held_back);
	const res = await client.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/send-feedback`, {
		data: { drafts, verdicts: [] }
	});
	expect(res.ok(), await res.text()).toBeTruthy();

	// The studio's review page shows them well before the 5-minute fallback poll.
	await expect(page.getByTestId('comment-card')).toHaveCount(drafts.length, { timeout: 5_000 });
	await notReloaded(page);
});

test('schedule_bar_moves_in_other_tab', async ({ page, browser }) => {
	const res = await page.request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(res.ok(), await res.text()).toBeTruthy();
	const f = (await res.json()) as { lead_email: string; projects: Record<string, string>; milestones: Record<string, string> };

	await signInAs(page, f.lead_email);
	const opened = liveOpen(page);
	await page.goto('/schedule');
	await page.locator('html[data-hydrated]').waitFor();
	await opened;
	await mark(page);

	// Another tab (another context, same Lead) renames a bar's milestone.
	const tab = await other(browser, f.lead_email);
	const renamed = 'Storyboard (live)';
	const patch = await tab.request.patch(`/api/projects/${f.projects.c}/milestones/${f.milestones.c_storyboard}`, {
		data: { name: renamed }
	});
	expect(patch.ok(), await patch.text()).toBeTruthy();

	await expect(page.getByText(renamed).first()).toBeVisible({ timeout: 5_000 });
	await notReloaded(page);
});

test('offline_then_online_catches_up', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const lead = await other(browser, f.lead.email);
	expect((await lead.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/unshare`)).ok()).toBeTruthy();

	await signInAs(page, f.client_lead!.email);
	const opened = liveOpen(page);
	await page.goto(`/projects/${f.project_id}/versions`);
	await page.locator('html[data-hydrated]').waitFor();
	await opened;
	await mark(page);

	// The phone loses the network; the change happens meanwhile.
	await page.context().setOffline(true);
	expect((await lead.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/share`)).ok()).toBeTruthy();
	await expect(page.getByText(`Version ${f.client_number}`, { exact: false })).toHaveCount(0);

	// Back online: the stream reopens from its last cursor and the change appears.
	const reopened = liveOpen(page);
	await page.context().setOffline(false);
	await reopened;
	await expect(page.getByText(`Version ${f.client_number}`, { exact: false }).first()).toBeVisible({ timeout: 10_000 });
	await notReloaded(page);
});

test('client_never_sees_logged_comment_live', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	const opened = liveOpen(page);
	await openReview(page, f);
	await opened;

	// Count what the client's review page fetches from here on.
	let refetches = 0;
	page.on('request', (r) => {
		if (r.url().includes(`/versions/${f.version_id}/comments`)) refetches += 1;
	});

	const lead = await other(browser, f.lead.email);
	const body = 'Logged from the call: secret studio wording';
	const res = await lead.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/logged-comments`, {
		data: { item_id: f.items[0].item_id, body, anchor: { kind: 'whole' } }
	});
	expect(res.ok(), await res.text()).toBeTruthy();

	// No hint reaches the client: nothing is refetched, nothing appears.
	await page.waitForTimeout(3_000);
	expect(refetches).toBe(0);
	await expect(page.locator('body')).not.toContainText(body);
});

test('project_home_refreshes_from_live_hints', async ({ page, browser }) => {
	// QA-2: the project page's load fetches the API directly (untracked by SvelteKit); it
	// declares `app:project:{id}`, which the live invalidator emits for planning changes.
	const res = await page.request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(res.ok(), await res.text()).toBeTruthy();
	const f = (await res.json()) as { lead_email: string; projects: Record<string, string>; milestones: Record<string, string> };

	await signInAs(page, f.lead_email);
	const opened = liveOpen(page);
	await page.goto(`/projects/${f.projects.c}`);
	await page.locator('html[data-hydrated]').waitFor();
	await opened;
	await mark(page);

	const tab = await other(browser, f.lead_email);
	const renamed = 'Storyboard (home live)';
	const patch = await tab.request.patch(`/api/projects/${f.projects.c}/milestones/${f.milestones.c_storyboard}`, {
		data: { name: renamed }
	});
	expect(patch.ok(), await patch.text()).toBeTruthy();

	await expect(page.getByText(renamed).first()).toBeVisible({ timeout: 5_000 });
	await notReloaded(page);
});

// S2 of the final review: the artist's open My work and bell hear of an assignment by themselves.
test('my_work_and_bell_update_when_a_comment_is_assigned', async ({ page, browser, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	const artist = f.artists[0];
	const lead = await other(browser, f.lead.email);
	const comments = (await (await lead.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`)).json()) as {
		comments?: { id: string; status: string }[];
		items?: { id: string; status: string }[];
	};
	const open = (comments.comments ?? comments.items ?? []).find((c) => c.status === 'open')!;
	expect(open, 'an open comment').toBeTruthy();
	const path = `/api/projects/${f.project_id}/comments/${open.id}/assignee`;
	// Start from nobody having it.
	expect((await lead.request.put(path, { data: { user_id: null } })).ok()).toBeTruthy();

	await signInAs(page, artist.email);
	const opened = liveOpen(page);
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	await opened;
	await mark(page);
	const card = page.locator(`[data-work-fix="${open.id}"]`);
	await expect(card).toHaveCount(0);

	// The page follows at once, though the message waits 30 seconds.
	const given = await lead.request.put(path, { data: { user_id: artist.user_id } });
	expect(given.ok(), await given.text()).toBeTruthy();
	await expect(card).toBeVisible({ timeout: 5_000 });

	// When the 30 seconds are over the bell counts the message, without a reload.
	const drained = await request.post(`${API}/api/test/notify/drain`, {
		data: { now: new Date(Date.now() + 60_000).toISOString() }
	});
	expect(drained.ok(), await drained.text()).toBeTruthy();
	await expect(page.getByRole('button', { name: /^Notifications, \d+ unread$/ })).toBeVisible({ timeout: 5_000 });
	await notReloaded(page);
});
