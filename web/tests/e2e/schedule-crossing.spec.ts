import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 5 S3: a change that would pass a client date. "Ask the client" raises a request and the
// bar stays; "They already agreed: record it" records the agreement and moves the bar with it;
// Cancel snaps back; each choice shows only to who may make it; blocked crossings say why.
//
// NOTE: written under the owner's "no browser runs in this slice" rule: type-checked by
// `npm run check`, NOT run. The one browser run happens after every slice has merged.
//
// The small schedule fixture (see schedule-change.spec.ts), dates relative to the server's
// today `T`: SCH-A (confirmed) "Layout review" T+5..T+9, its client date T+9, Meera; its
// "Final delivery" T+10..T+16 has a change waiting for the client (client date T+16).
// The month zoom is 32 px a day.
test.use({ baseURL: WEB });

const DAY = 32;

interface Seed {
	lead_email: string;
}
interface Small {
	today: string;
	planner: { id: string; email: string } | null;
	milestones: Record<string, string>;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function fixture(page: Page, planner = false): Promise<Small> {
	const res = await page.request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small', planner } });
	expect(res.ok(), `the schedule fixture must succeed: ${await res.text()}`).toBeTruthy();
	return res.json();
}

async function signIn(page: Page, email = seed.lead_email) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, today: string, view: 'person' | 'project' = 'project') {
	await page.goto(`/schedule?view=${view}&zoom=month&from=${addDays(today, -3)}`);
	await page.locator('html[data-hydrated]').waitFor();
}

function addDays(day: string, n: number): string {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d + n)).toISOString().slice(0, 10);
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
function words(start: string, end: string): string {
	const [, ms, ds] = start.split('-').map(Number);
	const [, me, de] = end.split('-').map(Number);
	return ms === me ? `${ds} to ${de} ${MONTHS[me - 1]}` : `${ds} ${MONTHS[ms - 1]} to ${de} ${MONTHS[me - 1]}`;
}

async function dragEnd(page: Page, bar: Locator, dx: number) {
	await bar.scrollIntoViewIfNeeded();
	const box = (await bar.boundingBox())!;
	const x = box.x + box.width - 3;
	const y = box.y + box.height / 2;
	await page.mouse.move(x, y);
	await page.mouse.down();
	for (let i = 1; i <= 8; i++) await page.mouse.move(x + (dx * i) / 8, y);
	await page.mouse.up();
}

const bar = (page: Page, name: RegExp) => page.locator('[data-timeline]').getByRole('button', { name });
const crossing = (page: Page) => page.getByRole('dialog', { name: 'Past the client date' });

/** Drag Layout review's end two days past its client date (T+9 → T+11). */
async function pastTheReview(page: Page) {
	await dragEnd(page, bar(page, /^Layout review,/), 2 * DAY);
	await expect(crossing(page)).toBeVisible();
}

test('drag_past_client_date_offers_two_choices', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	await pastTheReview(page);
	const dialog = crossing(page);
	await expect(dialog).toContainText(/Layout review's client date is .*This would move Layout review's end to/);
	// One choice, one main button named by it (UI audit 23 Dec, 64).
	await expect(dialog.getByRole('radio', { name: 'Ask the client' })).toBeChecked();
	await expect(dialog.getByRole('radio', { name: 'They already agreed' })).toBeVisible();
	await expect(dialog.getByRole('button', { name: 'Ask the client' })).toBeVisible();
	await dialog.getByRole('radio', { name: 'They already agreed' }).check();
	await expect(dialog.getByRole('button', { name: 'Record their agreement' })).toBeVisible();
	await expect(dialog.getByRole('link', { name: /Split it into tasks/ })).toHaveAttribute(
		'href',
		new RegExp(`#milestone-${fx.milestones.a_review}$`)
	);
	await expect(dialog).not.toContainText(/override|force/i);
});

test('ask_the_client_leaves_bar_and_shows_waiting', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	await pastTheReview(page);
	const dialog = crossing(page);
	// The reason is required.
	await dialog.getByRole('button', { name: 'Ask the client' }).click();
	await expect(dialog.getByText('Write the reason the client will read.')).toBeVisible();
	await dialog.getByLabel('Reason').fill('Lighting needs two more days');
	await dialog.getByRole('button', { name: 'Ask the client' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByText(/Asked the client to move Layout review/).first()).toBeVisible();
	const review = bar(page, /^Layout review,/);
	await expect(review).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 5), addDays(fx.today, 9))));
	await expect(review).toHaveAttribute('aria-label', /change waiting for the client/);
});

test('record_moves_bar_and_diamond_and_tooltip_says_recorded', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	await pastTheReview(page);
	await crossing(page).getByRole('radio', { name: 'They already agreed' }).check();
	await crossing(page).getByRole('button', { name: 'Record their agreement' }).click();
	const record = page.getByRole('dialog', { name: "Record the client's agreement" });
	await expect(record).toContainText(/The client agreed to move Layout review from .* to /);
	await record.getByLabel('Call').check();
	await record.getByLabel('Note for the record').fill('Agreed with Priya on the call');
	await record.getByRole('button', { name: 'Record and move' }).click();
	await expect(record).toBeHidden();
	const newEnd = addDays(fx.today, 11);
	await expect(bar(page, /^Layout review,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 5), newEnd)));
	const diamond = page.locator(`[data-agreed="${newEnd}"]`).first();
	await expect(diamond).toBeAttached();
	await diamond.hover();
	await expect(page.getByText(/Agreed for the client on a call/).first()).toBeVisible();
});

test('cancel_snaps_back', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	const before = await bar(page, /^Layout review,/).getAttribute('aria-label');
	await pastTheReview(page);
	await crossing(page).getByRole('button', { name: 'Cancel' }).click();
	await expect(crossing(page)).toBeHidden();
	await expect(bar(page, /^Layout review,/)).toHaveAttribute('aria-label', before!);
	// Nothing was asked.
	await expect(bar(page, /^Layout review,/)).not.toHaveAttribute('aria-label', /change waiting/);
});

test('artist_lead_without_record_sees_only_ask', async ({ page }) => {
	const fx = await fixture(page, true);
	await signIn(page, fx.planner!.email);
	await open(page, fx.today);
	await pastTheReview(page);
	const dialog = crossing(page);
	await expect(dialog.getByRole('button', { name: 'Ask the client' })).toBeVisible();
	await expect(dialog.getByRole('radio', { name: 'They already agreed' })).toHaveCount(0);
});

test('keyboard_crossing_from_change_dialog', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	const review = bar(page, /^Layout review,/);
	await review.focus();
	await page.keyboard.press('Enter');
	const change = page.getByRole('dialog', { name: 'Change: Layout review' });
	await expect(change).toBeVisible();
	const later = change.getByRole('group', { name: 'Move the end' }).getByRole('button', { name: /1 day later/ });
	await later.press('Enter');
	await later.press('Enter');
	await change.getByRole('button', { name: 'Save' }).press('Enter');
	await expect(crossing(page)).toBeVisible();
	// Everything by keyboard: the reason, then Ask.
	await crossing(page).getByLabel('Reason').fill('Two more days');
	await crossing(page).getByRole('button', { name: 'Ask the client' }).press('Enter');
	await expect(crossing(page)).toBeHidden();
	await expect(bar(page, /^Layout review,/)).toHaveAttribute('aria-label', /change waiting for the client/);
	// Focus is back on the bar.
	await expect(bar(page, /^Layout review,/)).toBeFocused();
});

// Plan named this `sent_plan_crossing_is_blocked_with_sentence`; the fixture's sent plan (SCH-B)
// has no client dates yet, so the browser covers the other block (a change already waiting).
// `plan_sent` is covered by db `blocked_when_plan_sent_or_request_pending`.
test('blocked_crossing_is_explained_with_sentence', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today);
	await dragEnd(page, bar(page, /^Final delivery,/), 2 * DAY);
	const dialog = crossing(page);
	await expect(dialog).toBeVisible();
	await expect(dialog).toContainText('A change to this date is already waiting for the client.');
	await expect(dialog.getByRole('button', { name: 'Ask the client' })).toHaveCount(0);
	await expect(dialog.getByRole('radio', { name: 'They already agreed' })).toHaveCount(0);
	await expect(dialog.getByRole('link', { name: /Open Final delivery on the project page/ })).toBeVisible();
});
