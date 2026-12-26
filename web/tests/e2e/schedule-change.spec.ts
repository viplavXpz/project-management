import { expect, test, type Locator, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { API, WEB } from './stack';

// Plan 5 S2: changing work from the schedule: drag, resize, reassign, the consent question, the
// double-booking warning, a stale save, and the keyboard and phone alternatives.
//
// NOTE: written under the owner's "no browser runs in this slice" rule: type-checked by
// `npm run check`, NOT run. The one browser run happens after every slice has merged.
//
// Starts from the test seed and the small schedule fixture (see schedule-read.spec.ts). Dates
// are relative to the server's today `T`:
//   SCH-A (confirmed): "Final delivery" T+10..T+16 (a delivery with the client date T+16 and a
//     change waiting), tasks "Lighting" T+10..T+13 (Ravi) and "Comp" T+12..T+16 (unassigned).
//   SCH-B (sent): "Animation" T-2..T+6 (Meera), "Client review" T+7..T+12 (Ravi, a review).
//   SCH-C (draft): "Storyboard" T..T+8 (Kavya, a freelancer), "Delivery" T+9..T+15 (unassigned).
// The month zoom is 32 px a day.
test.use({ baseURL: WEB });

const DAY = 32;

interface Seed {
	lead_email: string;
}
interface Small {
	today: string;
	people: Record<string, { id: string; email: string }>;
	milestones: Record<string, string>;
	tasks: Record<string, string>;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function fixture(page: Page): Promise<Small> {
	const res = await page.request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(res.ok(), `the schedule fixture must succeed: ${await res.text()}`).toBeTruthy();
	return res.json();
}

async function signIn(page: Page) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email: seed.lead_email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, today: string, view: 'person' | 'project') {
	await page.goto(`/schedule?view=${view}&zoom=month&from=${addDays(today, -3)}`);
	await page.locator('html[data-hydrated]').waitFor();
}

/** What the page sends from now on to an address matching `path`, other than GETs: a press that
 *  only says what is missing must send nothing. */
function writesTo(page: Page, path: RegExp): string[] {
	const seen: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && path.test(new URL(r.url()).pathname)) seen.push(`${r.method()} ${r.url()}`);
	});
	return seen;
}

function addDays(day: string, n: number): string {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d + n)).toISOString().slice(0, 10);
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
/** "3 to 7 December", the way a bar's name says it. */
function words(start: string, end: string): string {
	const [, ms, ds] = start.split('-').map(Number);
	const [, me, de] = end.split('-').map(Number);
	return ms === me ? `${ds} to ${de} ${MONTHS[me - 1]}` : `${ds} ${MONTHS[ms - 1]} to ${de} ${MONTHS[me - 1]}`;
}

/** Drag from a point of `bar` by (dx, dy) pixels, in small steps. `at` picks the grab point. */
async function drag(page: Page, bar: Locator, dx: number, dy = 0, at: 'body' | 'start' | 'end' = 'body') {
	await bar.scrollIntoViewIfNeeded();
	const box = (await bar.boundingBox())!;
	const x = at === 'start' ? box.x + 3 : at === 'end' ? box.x + box.width - 3 : box.x + box.width / 2;
	const y = box.y + box.height / 2;
	await page.mouse.move(x, y);
	await page.mouse.down();
	const steps = 8;
	for (let i = 1; i <= steps; i++) await page.mouse.move(x + (dx * i) / steps, y + (dy * i) / steps);
	await page.mouse.up();
}

const bar = (page: Page, name: RegExp) => page.locator('[data-timeline]').getByRole('button', { name });

/** The Unassigned jobs wait behind one line ("Unassigned: 3 · Show", round 4, ui 9): open it. */
async function openTray(page: Page) {
	const toggle = page.getByTestId('tray-toggle');
	if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click();
	await expect(toggle).toHaveAttribute('aria-expanded', 'true');
}

async function centreOf(row: Locator) {
	const box = (await row.boundingBox())!;
	return box.y + box.height / 2;
}

test('drag_moves_an_internal_milestone_and_its_tasks @ci', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'project');
	// The delivery band of SCH-A, two days earlier (earlier is always free): its tasks go too.
	const band = bar(page, /^Final delivery,/);
	await drag(page, band, -2 * DAY);
	// The toast says what moved with it (P-7), not just "Saved". It lasts a few seconds: look first.
	await expect(page.getByTestId('toast').filter({ hasText: /Moved Final delivery and its \d+ tasks?/ })).toBeVisible();
	const start = addDays(fx.today, 8);
	await expect(bar(page, /^Final delivery,/)).toHaveAttribute('aria-label', new RegExp(words(start, addDays(fx.today, 14))));
	await expect(bar(page, /^Lighting,/)).toHaveAttribute('aria-label', new RegExp(words(start, addDays(fx.today, 11))));
});

test('resize_end_and_snap_back_on_refusal', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	// Kavya's Storyboard, end one day later: applied.
	const board = bar(page, /^Storyboard,/);
	await drag(page, board, DAY, 0, 'end');
	await expect(bar(page, /^Storyboard,/)).toHaveAttribute('aria-label', new RegExp(words(fx.today, addDays(fx.today, 9))));
	// The delivery's start dragged over its Lighting task is refused, and the bar snaps back.
	await page.getByRole('group', { name: 'Rows' }).getByRole('button', { name: 'By project' }).click();
	const delivery = bar(page, /^Final delivery,/);
	const before = await delivery.getAttribute('aria-label');
	await drag(page, delivery, 4 * DAY, 0, 'start');
	await expect(page.getByRole('alert').filter({ hasText: /task/i })).toBeVisible();
	await expect(bar(page, /^Final delivery,/)).toHaveAttribute('aria-label', before!);
});

/**
 * Gate QA-2: taking someone's last work on a project ends their access to it, so the schedule
 * asks first (a warning naming them). Confirms it when asked; answers whether it was.
 */
async function endAccessIfAsked(page: Page): Promise<boolean> {
	const dialog = page.getByRole('dialog', { name: 'Before this changes: access ends' });
	try {
		await dialog.waitFor({ timeout: 3000 });
	} catch {
		return false;
	}
	await expect(dialog).toContainText(/has no other work on this project, so this ends their access to it/);
	await dialog.getByRole('button', { name: 'Confirm and end access' }).click();
	await expect(dialog).toBeHidden();
	return true;
}

test('drag_to_another_person_reassigns', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	const lighting = bar(page, /^Lighting, .*Ravi/);
	const meera = page.getByRole('group', { name: 'Meera' });
	const dy = (await centreOf(meera)) - (await centreOf(page.getByRole('group', { name: 'Ravi' })));
	await drag(page, lighting, 0, dy);
	await endAccessIfAsked(page);
	await expect(page.getByRole('group', { name: 'Meera' }).getByRole('button', { name: /^Lighting,/ })).toBeVisible();
	await expect(page.getByRole('group', { name: 'Ravi' }).getByRole('button', { name: /^Lighting,/ })).toHaveCount(0);
});

test('tray_to_person_assigns', async ({ page }) => {
	// The tray is above the rows now: a tall window shows both ends of the drag.
	await page.setViewportSize({ width: 1280, height: 1100 });
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	await openTray(page);
	const item = page.locator('[data-tray-item]').filter({ hasText: 'Comp' });
	await item.scrollIntoViewIfNeeded();
	const from = (await item.boundingBox())!;
	const ravi = page.getByRole('group', { name: 'Ravi' });
	await ravi.scrollIntoViewIfNeeded();
	// A person's row spans the whole scrolling width, so aim at the part of it that is on screen.
	const row = (await ravi.boundingBox())!;
	const view = (await page.locator('[data-timeline]').boundingBox())!;
	await page.mouse.move(from.x + 10, from.y + 10);
	await page.mouse.down();
	await page.mouse.move(view.x + view.width / 2, row.y + row.height / 2, { steps: 10 });
	await page.mouse.up();
	await expect(page.getByRole('group', { name: 'Ravi' }).getByRole('button', { name: /^Comp,/ })).toBeVisible();
});

test('sent_plan_asks_before_moving @ci', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	await drag(page, bar(page, /^Client review,/), DAY);
	const dialog = page.getByRole('dialog', { name: 'Take the plan back to draft?' });
	await expect(dialog).toContainText("This project's plan is waiting for the client's confirmation");
	// Cancel leaves it as it was.
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(bar(page, /^Client review,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 7), addDays(fx.today, 12))));
	await drag(page, bar(page, /^Client review,/), DAY);
	await page.getByRole('dialog', { name: 'Take the plan back to draft?' }).getByRole('button', { name: 'Change it and reopen the plan' }).click();
	await expect(bar(page, /^Client review,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 8), addDays(fx.today, 13))));
});

test('double_booking_warning_after_move', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	// Kavya's Storyboard onto Meera, who is busy on Animation.
	const meera = page.getByRole('group', { name: 'Meera' });
	const kavya = page.getByRole('group', { name: 'Kavya' });
	const dy = (await centreOf(meera)) - (await centreOf(kavya));
	await drag(page, bar(page, /^Storyboard,/), 0, dy);
	// Storyboard is Kavya's only work there: her access ends, and that is asked first.
	expect(await endAccessIfAsked(page)).toBe(true);
	const warning = page.getByTestId('toast').filter({ hasText: /Meera is now double-booked/ });
	await expect(warning).toBeVisible();
	// A warning, not an error (the change is saved), and one that names people waits to be dismissed (P-4).
	await expect(warning).toHaveClass(/warning/);
	await expect(warning).not.toHaveClass(/error/);
	await warning.getByRole('button', { name: 'Dismiss' }).click();
	await expect(warning).toHaveCount(0);
});

// QA-1: letting go outside the grid (the header band, the name column, below the rows) cancels.
async function dropAt(page: Page, from: Locator, to: { x: number; y: number }) {
	await from.scrollIntoViewIfNeeded();
	const box = (await from.boundingBox())!;
	const x = box.x + box.width / 2;
	const y = box.y + box.height / 2;
	await page.mouse.move(x, y);
	await page.mouse.down();
	for (let i = 1; i <= 8; i++) await page.mouse.move(x + ((to.x - x) * i) / 8, y + ((to.y - y) * i) / 8);
	await page.mouse.up();
}

for (const where of ['header band', 'name column', 'below the rows'] as const) {
	test(`drop_on_${where.replace(/ /g, '_')}_cancels_with_no_write`, async ({ page }) => {
		const fx = await fixture(page);
		await signIn(page);
		await open(page, fx.today, 'person');
		const writes: string[] = [];
		page.on('request', (r) => {
			if (r.method() === 'POST' && r.url().includes('/schedule/change')) writes.push(r.url());
		});
		const storyboard = bar(page, /^Storyboard,/);
		const before = await storyboard.getAttribute('aria-label');
		const scroller = (await page.locator('[data-timeline]').boundingBox())!;
		const header = (await page.locator('[data-timeline-header]').boundingBox())!;
		const rowName = (await page.getByRole('group', { name: 'Meera' }).locator('[data-row-head]').boundingBox())!;
		const point =
			where === 'header band'
				? { x: scroller.x + 600, y: header.y + header.height / 2 }
				: where === 'name column'
					? { x: rowName.x + rowName.width / 2, y: rowName.y + rowName.height / 2 }
					: { x: scroller.x + 600, y: scroller.y + scroller.height - 3 };
		await dropAt(page, storyboard, point);
		await page.waitForTimeout(700);
		expect(writes, 'nothing may be written').toEqual([]);
		await expect(storyboard).toHaveAttribute('aria-label', before!);
		await expect(page.getByTestId('toast')).toHaveCount(0);
	});
}

test('legend_has_the_keyboard_hint_and_narrow_bars_have_a_tooltip', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await page.goto(`/schedule?view=project&zoom=year&from=${addDays(fx.today, -3)}`);
	await page.locator('html[data-hydrated]').waitFor();
	// The legend is behind "?" (the Legend button).
	await expect(page.getByText('Use arrow keys to move between bars; Enter to change.')).toHaveCount(0);
	await page.getByRole('button', { name: 'Legend' }).click();
	await expect(page.getByText('Use arrow keys to move between bars; Enter to change.')).toBeVisible();
	// At the year zoom a bar is only a few pixels wide: its name is in its tooltip.
	const narrow = page.locator('[data-timeline] [data-bar][title]').first();
	await expect(narrow).toHaveAttribute('title', /of /);
});

test('two_tabs_second_save_refreshes', async ({ page, context }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	const other = await context.newPage();
	// Live updates would refresh the second tab by themselves; this tab has lost its stream
	// (a phone that went to sleep), so it still shows the old dates when the first tab saves.
	await other.route('**/api/live**', (route) => route.abort());
	await open(other, fx.today, 'person');
	// The first tab moves Storyboard a day; the second still shows the old dates.
	await drag(page, bar(page, /^Storyboard,/), DAY);
	await expect(page.getByText('Saved').first()).toBeVisible();
	await drag(other, bar(other, /^Storyboard,/), 2 * DAY);
	await expect(other.getByText(/Someone else just changed this/).first()).toBeVisible();
	await expect(bar(other, /^Storyboard,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 1), addDays(fx.today, 9))));
});

test('keyboard_alternative_for_every_drag', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	const press = async (locator: Locator) => {
		await locator.focus();
		await page.keyboard.press('Enter');
	};
	// Move: the whole bar one day later.
	let board = bar(page, /^Storyboard,/);
	await board.focus();
	await page.keyboard.press('Enter');
	let dialog = page.getByRole('dialog', { name: 'Change: Storyboard' });
	await press(dialog.getByRole('button', { name: 'Move the whole bar 1 day later' }));
	await press(dialog.getByRole('button', { name: 'Save' }));
	await expect(bar(page, /^Storyboard,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 1), addDays(fx.today, 9))));
	// Resize: the end one week later.
	board = bar(page, /^Storyboard,/);
	await board.focus();
	await page.keyboard.press('Space');
	dialog = page.getByRole('dialog', { name: 'Change: Storyboard' });
	await press(dialog.getByRole('button', { name: 'Move the end 1 week later' }));
	await press(dialog.getByRole('button', { name: 'Save' }));
	await expect(bar(page, /^Storyboard,/)).toHaveAttribute('aria-label', new RegExp(words(addDays(fx.today, 1), addDays(fx.today, 16))));
	// Reassign, then unassign (the tray), then assign from the tray.
	for (const [to, expectIn] of [['Ravi', 'Ravi'], ['No one (unassigned)', null], ['Meera', 'Meera']] as const) {
		const b = page.locator('[data-timeline], [data-tray-drop]').getByRole('button', { name: /^Storyboard/ }).first();
		await b.focus();
		await page.keyboard.press('Enter');
		dialog = page.getByRole('dialog', { name: 'Change: Storyboard' });
		await press(dialog.getByRole('combobox', { name: /Person|With/ }));
		// Arrow keys move the list's highlight; Enter picks the highlighted option.
		const option = page.getByRole('option', { name: to });
		await page.keyboard.press('Home');
		for (let i = 0; i < 15 && (await option.getAttribute('data-highlighted')) === null; i++) await page.keyboard.press('ArrowDown');
		await expect(option).toHaveAttribute('data-highlighted', '');
		await page.keyboard.press('Enter');
		await press(dialog.getByRole('button', { name: 'Save' }));
		await expect(dialog).toBeHidden();
		await endAccessIfAsked(page);
		if (expectIn) await expect(page.getByRole('group', { name: expectIn }).getByRole('button', { name: /^Storyboard,/ })).toBeVisible();
		else {
			await openTray(page);
			await expect(page.locator('[data-tray-item]').filter({ hasText: 'Storyboard' })).toBeVisible();
		}
	}
});

test('phone_list_change_dialog', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await page.setViewportSize({ width: 375, height: 812 });
	await page.goto(`/schedule?view=person&from=${addDays(fx.today, -3)}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: /^Storyboard, Atlas reel/ }).click();
	const dialog = page.getByRole('dialog', { name: 'Change: Storyboard' });
	await dialog.getByRole('button', { name: 'Move the whole bar 1 day later' }).click();
	await dialog.getByRole('button', { name: 'Save' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.getByRole('button', { name: /^Storyboard, Atlas reel/ })).toContainText(`${Number(addDays(fx.today, 1).slice(8))}`);
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('a_double_booking_is_one_row_and_fixed_by_giving_a_job_to_someone_free', async ({ page }) => {
	const fx = (await fixture(page)) as Small & { double_booked: { person: string; start: string; end: string } };
	await signIn(page);
	await open(page, fx.today, 'person');
	// The title says it, and there is one row for the person and period.
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Schedule');
	await expect(page.getByTestId('clash-row')).toHaveCount(1);
	await expect(page.getByTestId('clash-row')).toContainText('Meera');
	// The clash row opens the jobs. Nobody is chosen at first: a press with nobody picked gives
	// nothing and says so (UI audit 24 Dec, stu 11), and sends nothing (round 3, 9.6).
	await page.getByTestId('clash-row').getByRole('button', { name: /^Reassign/ }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByTestId('clash-jobs').locator('li')).toHaveCount(2);
	const changes = writesTo(page, /\/schedule\/change$/);
	await dialog.getByTestId('give-job').first().click();
	await expect(dialog.getByRole('alert')).toContainText('Choose who gets');
	// Someone free (the list also offers people busy on some of the days).
	await pickOption(dialog.getByRole('combobox', { name: /^Give / }).first(), /, free\s*$/);
	await expect(dialog.getByTestId('give-job').first()).toHaveText(/^Give to /);
	// Checked again just before the real press, so a late save of the empty one is caught too.
	expect(changes).toEqual([]);
	await dialog.getByTestId('give-job').first().click();
	// Kavya's only work may end her access, which is asked first.
	await endAccessIfAsked(page);
	await expect(page.getByTestId('toast').first()).toBeVisible();
	await expect(page.getByTestId('clash-row')).toHaveCount(0, { timeout: 15_000 });
	expect(changes.length).toBeGreaterThan(0);
});

test('tray_is_one_line_above_the_rows_until_shown', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	// Round 4, ui 9: folded to one line before the timeline, so the timeline starts high.
	const line = page.getByTestId('tray-line');
	await expect(line).toHaveText(/^Unassigned: \d+\s*·\s*Show$/);
	await expect(page.locator('[data-tray-item]')).toHaveCount(0);
	const lineY = (await line.boundingBox())!.y;
	const timelineY = (await page.locator('[data-timeline]').boundingBox())!.y;
	expect(lineY).toBeLessThan(timelineY);
	// Show opens the tray above the rows; Hide folds it again.
	await page.getByTestId('tray-toggle').click();
	const tray = page.getByRole('region', { name: /Unassigned/ });
	await expect(tray.locator('[data-tray-item]').first()).toBeVisible();
	expect((await tray.boundingBox())!.y).toBeLessThan((await page.locator('[data-timeline]').boundingBox())!.y);
	await page.getByTestId('tray-toggle').click();
	await expect(page.locator('[data-tray-item]')).toHaveCount(0);
});

test('people_with_nothing_planned_fold_under_one_line', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	// Round 3, ui 10 (tested in round 4, tc 4): the double-booked first, then work, the idle folded.
	const rows = page.locator('[data-timeline]').getByRole('group');
	// Meera (double-booked) and Kavya (work past the day her access ends) need a look: they come first.
	await expect(rows.first()).toBeVisible();
	expect((await rows.evaluateAll((els) => els.slice(0, 2).map((e) => e.getAttribute('aria-label')))).sort()).toEqual(['Kavya', 'Meera']);
	// Round 5, ui S3: drawn as the Unassigned fold is, "<what> · Show".
	const line = page.getByTestId('idle-line');
	const toggle = page.getByTestId('idle-toggle');
	await expect(line).toHaveText(/^\d+ with nothing planned\s*·\s*Show$/);
	const idle = Number((await line.textContent())!.match(/\d+/)![0]);
	await expect(toggle).toHaveAccessibleName(`Show the ${idle} with nothing planned`);
	const before = await rows.count();
	await toggle.click();
	await expect(toggle).toHaveText('Hide');
	await expect(toggle).toHaveAttribute('aria-expanded', 'true');
	await expect(rows).toHaveCount(before + idle);
	// Both folds are the same size of type.
	const size = (l: Locator) => l.evaluate((el) => getComputedStyle(el).fontSize);
	expect(await size(toggle)).toBe(await size(page.getByTestId('tray-toggle')));
	expect(await size(line)).toBe(await size(page.getByTestId('tray-line')));
});

test('a_bar_dropped_on_the_folded_unassigned_line_is_unassigned_without_opening_it', async ({ page }) => {
	// A tall window shows both ends of the drag (the line is above the rows).
	await page.setViewportSize({ width: 1280, height: 1100 });
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	// Round 5, tc 8: the folded line is a drop target of its own.
	const line = page.getByTestId('tray-line');
	await expect(page.getByTestId('tray-toggle')).toHaveAttribute('aria-expanded', 'false');
	const count = Number((await line.textContent())!.match(/Unassigned: (\d+)/)![1]);
	const lighting = bar(page, /^Lighting, .*Ravi/);
	await lighting.scrollIntoViewIfNeeded();
	await line.scrollIntoViewIfNeeded();
	const from = (await lighting.boundingBox())!;
	const to = (await line.boundingBox())!;
	await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
	await page.mouse.down();
	await page.mouse.move(to.x + 60, to.y + to.height / 2, { steps: 10 });
	await page.mouse.up();
	await endAccessIfAsked(page);
	await expect(line).toHaveText(new RegExp(`^Unassigned: ${count + 1}\\s*·\\s*Show$`));
	await expect(page.getByTestId('tray-toggle')).toHaveAttribute('aria-expanded', 'false');
	await expect(page.getByRole('group', { name: 'Ravi' }).getByRole('button', { name: /^Lighting,/ })).toHaveCount(0);
	await openTray(page);
	await expect(page.locator('[data-tray-item]').filter({ hasText: 'Lighting' })).toBeVisible();
});

test('back_forward_and_today_move_the_timeline_and_the_legend_hides_behind_a_button', async ({ page }) => {
	const fx = await fixture(page);
	await signIn(page);
	await open(page, fx.today, 'person');
	const scroller = page.locator('[data-timeline]');
	const before = await scroller.evaluate((el) => el.scrollLeft);
	await page.getByRole('button', { name: 'Later' }).click();
	await expect.poll(() => scroller.evaluate((el) => el.scrollLeft)).toBeGreaterThan(before);
	const later = await scroller.evaluate((el) => el.scrollLeft);
	await page.getByRole('button', { name: 'Earlier' }).click();
	await expect.poll(() => scroller.evaluate((el) => el.scrollLeft)).toBeLessThan(later);
	await page.getByRole('button', { name: 'Today' }).click();
	await expect(page.getByRole('note', { name: 'Legend' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Legend' }).click();
	await expect(page.getByRole('note', { name: 'Legend' })).toBeVisible();
});
