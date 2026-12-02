import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { chooseFrom, panelOf } from './studio-helpers';

// Plan 4 Slice E (E3): the studio's feedback board: assignment, status actions, rounds and
// extra-round decisions, the My work feed. Every test starts from the review fixture
// (`POST /api/test/review-fixture`, states `sent`, `assigned`, `addressed`, `extra_pending`).
//
// Written in E3 and checked with `npm run check`; per the owner's rule of 30 Nov these specs run
// in the plan's one full browser run after every slice has merged (not run in the lane).
test.use({ baseURL: WEB });

interface Person {
	user_id: string;
	email: string;
}
interface Fixture {
	project_id: string;
	version_id: string;
	items: { item_id: string; slot_id: string; file_id: string }[];
	lead: Person;
	artists: Person[];
	client_lead: Person | null;
	round_id?: string;
	request_id?: string;
	comment_ids?: string[];
}

async function fixture(page: Page, body: Record<string, unknown>): Promise<Fixture> {
	const res = await page.request.post(`${API}/api/test/review-fixture`, { data: { kind: 'image', ...body } });
	expect(res.ok(), `the review fixture (${String(body.state)}) must succeed`).toBeTruthy();
	return res.json();
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function board(page: Page, f: Fixture) {
	await page.goto(`/projects/${f.project_id}/feedback`);
	await page.locator('html[data-hydrated]').waitFor();
}

const row = (page: Page, n: number) => page.getByTestId('board-row').filter({ hasText: `#${n}` });

test('lead_assigns_and_artist_sees_fix_in_me_fixes', async ({ page, browser }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await expect(page.getByTestId('board-row')).toHaveCount(3);
	const first = row(page, 1);
	await first.getByRole('button', { name: /Assign/ }).first().click();
	// Typed with real key events, as the combobox opens on them (fill sends none).
	await first.getByRole('combobox').focus();
	await page.keyboard.type('Artist 1');
	// The board's own Assignee filter is a native select with the same names: pick from the open list.
	await page.getByRole('listbox').getByRole('option', { name: /Artist 1/ }).first().click();
	await expect(first.getByTestId('row-assignee')).not.toHaveText('Not assigned');

	const artist = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(artist, f.artists[0].email);
	const res = await artist.request.get('/api/me/fixes');
	expect(res.ok()).toBeTruthy();
	const fixes = (await res.json()) as { comment_id: string; link: string }[];
	expect(fixes.map((x) => x.comment_id)).toContain(f.comment_ids![0]);
	expect(fixes[0].link).toContain(`/projects/${f.project_id}/versions/${f.version_id}?item=`);
});

test('artist_starts_and_marks_not_changing_with_reason', async ({ page, browser }) => {
	const f = await fixture(page, { state: 'assigned' });
	await signInAs(page, f.artists[0].email);
	await board(page, f);
	const mine = page.getByTestId('board-row').filter({ hasText: 'Open' }).first();
	await mine.getByRole('button', { name: 'Start' }).click();
	await expect(mine.getByTestId('row-status')).toHaveText('In progress');
	await mine.getByRole('button', { name: 'Not changing' }).click();
	await mine.getByLabel(/Why isn't this changing/).fill('The logo size is fixed by the brand book.');
	await mine.getByRole('button', { name: 'Mark as not changing' }).click();
	await expect(mine.getByTestId('row-status')).toHaveText('Not changing');

	// The client reads the reason.
	const client = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(client, f.client_lead!.email);
	await client.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await client.locator('html[data-hydrated]').waitFor();
	await expect(client.getByText('Not changing: The logo size is fixed by the brand book.')).toBeVisible();
});

test('artist_ticks_addresses_and_share_marks_addressed', async ({ page }) => {
	const f = await fixture(page, { state: 'addressed', items: 3 });
	await signInAs(page, f.lead.email);
	await board(page, f);
	// Eight of the nine comments were ticked and shared: the board shows them addressed.
	await page.getByLabel('Status').selectOption('addressed');
	await expect(page.getByTestId('board-row')).toHaveCount(8);
});

test('extra_round_rows_wait_until_accepted', async ({ page }) => {
	const f = await fixture(page, { state: 'extra_pending' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	const only = page.getByTestId('board-row').first();
	await expect(only).toContainText('Waiting for a Lead to accept the extra round');
	await expect(only.getByRole('button', { name: 'Start' })).toHaveCount(0);
	await expect(only.getByRole('button', { name: /Assign/ })).toHaveCount(0);
	await expect(page.getByText(/Extra round 1 · /)).toBeVisible();
	await page.getByRole('button', { name: 'Accept extra round' }).click();
	await expect(only).not.toContainText('Waiting for a Lead to accept the extra round');
	await expect(only.getByRole('button', { name: 'Start' })).toBeVisible();
});

test('mark_round_not_counted_updates_counts_everywhere', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await expect(page.getByTestId('feedback-board')).toContainText('counted');
	await page.getByRole('button', { name: /Mark not counted/ }).click();
	await page.getByLabel('Reason').fill('Agreed on a call: the client re-sent it.');
	await page.getByRole('dialog').getByRole('button', { name: 'Mark not counted' }).click();
	await expect(page.getByTestId('feedback-board')).toContainText('not counted');
	// The project page shows the same history line.
	await page.goto(`/projects/${f.project_id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await chooseFrom(page.locator('header'), 'Review fixture', 'Review rounds');
	await expect(panelOf(page)).toContainText('not counted');
});

test('snapshot_fallback_icon_without_worker', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	// No worker has made a snapshot: every row still has a picture cell with a name.
	await expect(page.getByTestId('thumb-fallback')).toHaveCount(3);
	await expect(page.getByTestId('thumb-fallback').first()).toHaveAttribute('aria-label', /of .+|View of .+/);
});

test('feedback_board_axe_clean', async ({ page }) => {
	const f = await fixture(page, { state: 'assigned' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await expect(page.getByTestId('board-row').first()).toBeVisible();
	const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze();
	expect(results.violations).toEqual([]);
});

test('board_by_keyboard', async ({ page }) => {
	const f = await fixture(page, { state: 'assigned' });
	await signInAs(page, f.artists[0].email);
	await board(page, f);
	// "Assigned to me" is a checkbox: Space toggles it.
	await page.getByLabel('Assigned to me').focus();
	await page.keyboard.press('Space');
	await expect(page.getByTestId('board-row')).toHaveCount(2);
	// Start a comment without the mouse.
	const first = page.getByTestId('board-row').first();
	const id = await first.getAttribute('data-comment');
	await first.getByRole('button', { name: 'Start' }).focus();
	await page.keyboard.press('Enter');
	await expect(page.locator(`[data-comment="${id}"]`).getByTestId('row-status')).toHaveText('In progress');
});
