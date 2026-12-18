import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { panelOf } from './studio-helpers';
import { pickOption } from './controls';

// Plan 4 Slice E (E3), redesign W1: what the studio's feedback board did, in the review room (the old
// address lands there with the project's whole list): assignment, several at once, status actions, filters,
// rounds and extra-round decisions, the My work feed. Every test starts from the review fixture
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
	await expect(page).toHaveURL(new RegExp(`/projects/${f.project_id}/versions/[0-9a-f-]+\\?all=1$`));
	await page.locator('html[data-hydrated]').waitFor();
}

const cards = (page: Page) => page.getByTestId('comment-card');
const row = (page: Page, n: number) =>
	cards(page).filter({ has: page.getByTestId('comment-tag').getByText(String(n), { exact: true }) });
const work = async (page: Page, n: number, item: string | RegExp) => {
	await page.getByRole('button', { name: `Work on comment ${n}` }).click();
	await page.getByRole('menuitem', { name: item }).click();
};

test('lead_assigns_and_artist_sees_fix_in_me_fixes', async ({ page, browser }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await expect(cards(page)).toHaveCount(3);
	const first = row(page, 1);
	await first.getByTestId('assign').click();
	// Typed with real key events, as the combobox opens on them (fill sends none).
	await first.getByRole('combobox').focus();
	await page.keyboard.type('Artist 1');
	await page.getByRole('listbox').getByRole('option', { name: /Artist 1/ }).first().click();
	await expect(first.getByTestId('assignee-line')).toHaveText(/Artist 1/);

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
	const strip = page.getByTestId('work-strip').first();
	const mine = cards(page).filter({ has: strip }).first();
	const id = await mine.getAttribute('data-comment');
	const card = page.locator(`[data-testid="comment-card"][data-comment="${id}"]`);
	await card.getByRole('button', { name: 'In progress' }).click();
	await expect(card).toHaveAttribute('data-status', 'in_progress');
	// Owner answer 6: Done waits for the next version, and can be taken back. The status does not move.
	await card.getByRole('button', { name: 'Done', exact: true }).click();
	await expect(card.getByRole('button', { name: 'Done', exact: true })).toHaveAttribute('aria-pressed', 'true');
	await expect(card).toHaveAttribute('data-status', 'in_progress');
	await card.getByRole('button', { name: 'In progress' }).click();
	await expect(card.getByRole('button', { name: 'In progress' })).toHaveAttribute('aria-pressed', 'true');
	await card.getByRole('button', { name: /^Work on comment/ }).click();
	await page.getByRole('menuitem', { name: 'Not changing…' }).click();
	await expect(card.getByRole('button', { name: 'Not changing it' })).toHaveAttribute('aria-disabled', 'true');
	await card.getByLabel(/Why isn't this changing/).fill('The logo size is fixed by the brand book.');
	await card.getByRole('button', { name: 'Not changing it' }).click();
	await expect(card).toHaveAttribute('data-status', 'not_changing');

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
	// Eight of the nine comments were ticked and shared: the list shows them fixed.
	await page.getByTestId('more-filters').click();
	await pickOption(page.getByRole('combobox', { name: 'Status' }), 'Fixed');
	await expect(cards(page)).toHaveCount(8);
});

test('extra_round_rows_wait_until_accepted', async ({ page }) => {
	const f = await fixture(page, { state: 'extra_pending' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	const only = cards(page).first();
	await expect(only).toContainText('Waiting for an answer to the extra round');
	await expect(only.getByRole('button', { name: /^Work on/ })).toHaveCount(0);
	await expect(only.getByTestId('assign')).toHaveCount(0);
	await expect(page.getByTestId('give-all')).toHaveCount(0);
	await expect(page.getByText(/Extra round 1 · /)).toBeVisible();
	await page.getByRole('button', { name: 'Accept extra round' }).click();
	await expect(only).not.toContainText('Waiting for an answer to the extra round');
	await expect(only.getByTestId('assign')).toBeVisible();
	await work(page, 1, 'Start');
	await expect(only).toHaveAttribute('data-status', 'in_progress');
	await work(page, 1, 'Undo start');
	await expect(only).toHaveAttribute('data-status', 'open');
});

test('mark_round_not_counted_updates_counts_everywhere', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await page.getByTestId('room-menu').click();
	await page.getByRole('menuitem', { name: 'Review rounds' }).click();
	const rounds = page.getByRole('dialog', { name: 'Review rounds' });
	await expect(rounds).toContainText('counted');
	await rounds.getByRole('button', { name: /Mark not counted/ }).click();
	await page.getByLabel('Reason').fill('Agreed on a call: the client re-sent it.');
	await page.getByRole('dialog', { name: 'Mark this round not counted?' }).getByRole('button', { name: 'Mark not counted' }).click();
	await expect(rounds).toContainText('not counted');
	// The project page shows the same history line.
	await page.goto(`/projects/${f.project_id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('project-settings').getByRole('button', { name: 'See the rounds' }).click();
	await expect(panelOf(page)).toContainText('not counted');
});

test('snapshot_fallback_icon_without_worker', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	// No worker has made a snapshot: every row still has a picture with a name.
	await expect(page.getByTestId('thumb-fallback')).toHaveCount(3);
	await expect(page.getByTestId('thumb-fallback').first()).toHaveAttribute('aria-label', /of .+|View of .+/);
});

test('the_whole_list_is_axe_clean', async ({ page }) => {
	const f = await fixture(page, { state: 'assigned' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await expect(cards(page).first()).toBeVisible();
	const results = await new AxeBuilder({ page }).exclude('[data-testid="watermark"]').withTags(['wcag2a', 'wcag2aa']).analyze();
	expect(results.violations).toEqual([]);
});

test('my_comments_by_keyboard', async ({ page }) => {
	const f = await fixture(page, { state: 'assigned' });
	await signInAs(page, f.artists[0].email);
	await board(page, f);
	// "Mine": what is given to me.
	await page.getByRole('button', { name: 'Mine' }).focus();
	await page.keyboard.press('Space');
	await expect(cards(page)).toHaveCount(2);
	// Start a comment without the mouse.
	const first = cards(page).first();
	const id = await first.getAttribute('data-comment');
	await first.getByRole('button', { name: 'In progress' }).focus();
	await page.keyboard.press('Enter');
	await expect(page.locator(`[data-testid="comment-card"][data-comment="${id}"]`)).toHaveAttribute('data-status', 'in_progress');
});

test('lead_gives_several_at_once_and_takes_them_back', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.lead.email);
	await board(page, f);
	await page.getByRole('checkbox', { name: 'Select comment 1' }).check();
	await page.getByRole('checkbox', { name: 'Select comment 3' }).check();
	await expect(page.getByTestId('bulk-bar')).toContainText('2 selected');
	await page.getByTestId('bulk-bar').getByRole('button', { name: 'Give them to me' }).click();
	await expect(row(page, 1).getByTestId('assignee-line')).not.toHaveText('Assign');
	await expect(row(page, 2).getByTestId('assignee-line')).toHaveText('Assign');
	await expect(row(page, 3).getByTestId('assignee-line')).not.toHaveText('Assign');
	// All of them, then nobody.
	await page.getByRole('checkbox', { name: 'Select every comment that can be given out' }).check();
	await expect(page.getByTestId('bulk-bar')).toContainText('3 selected');
	await page.getByTestId('bulk-bar').getByRole('combobox').focus();
	await page.keyboard.type('Nobody');
	await page.getByRole('listbox').getByRole('option', { name: /Nobody/ }).click();
	await expect(row(page, 1).getByTestId('assignee-line')).toHaveText('Assign');
});

test('give_all_leaves_disputed_comments_out_and_says_so', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	// The reviewer disagrees with a comment that was already sent (M3: the flag stays).
	const list = async () =>
		(await (await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`)).json()).comments as {
			id: string;
			number: number;
			mine: boolean;
		}[];
	await signInAs(page, f.client_lead!.email);
	const theirs = (await list()).find((c) => !c.mine)!;
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.locator(`[data-comment="${theirs.id}"]`).getByRole('button', { name: 'Disagree' }).click();
	await expect(page.locator(`[data-testid="comment-card"][data-comment="${theirs.id}"]`).getByTestId('disputed')).toHaveText('You disagree');

	await signInAs(page, f.lead.email);
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(row(page, theirs.number).getByTestId('disputed')).toContainText('The client team disagrees on this: ');
	await expect(page.getByTestId('review-actions')).toContainText('1 disputed, ask the client first');
	await page.getByTestId('give-all').click();
	const dialog = page.getByRole('dialog', { name: 'Give the comments to' });
	if (await dialog.isVisible().catch(() => false)) await dialog.getByRole('button', { name: 'Give them to me' }).click();
	await expect(page.getByTestId('toast').first()).toContainText('1 disputed left out');
	await expect(row(page, theirs.number).getByTestId('assignee-line')).toHaveText('Assign');
});

test('a_client_never_gets_the_whole_list', async ({ page }) => {
	const f = await fixture(page, { state: 'sent' });
	await signInAs(page, f.client_lead!.email);
	expect((await page.goto(`/projects/${f.project_id}/feedback`))?.status()).toBe(404);
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}?all=1`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('room-menu').click();
	await expect(page.getByRole('menuitem', { name: /project's comments|Review rounds|All versions/ })).toHaveCount(0);
	// No artist is named anywhere, and nothing offers to give work out.
	await expect(page.getByTestId('studio-card-actions')).toHaveCount(0);
	await expect(page.locator('body')).not.toContainText('Artist 1');
});
