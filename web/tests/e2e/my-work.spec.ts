import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 5 S4: My work. Every test starts from the test seed, the small schedule fixture and the
// My work fixture: Meera (an artist) has one item overdue (Concept boards), one due today
// (Colour pass), and, besides her schedule work, the delivery task "Master export" on SCH-A, the
// internal task "Clean plates" (Retouch) and the client-review milestone "Layout review".
test.use({ baseURL: WEB });

interface Fixture {
	today: string;
	artist_email: string;
	project: string;
	milestones: Record<string, string>;
	tasks: Record<string, string>;
}
let fx: Fixture;
let leadEmail: string;

test.beforeEach(async ({ request }) => {
	const seed = await request.post(`${API}/api/test/seed`);
	expect(seed.ok(), 'the test seed must succeed').toBeTruthy();
	leadEmail = (await seed.json()).lead_email;
	const sched = await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(sched.ok(), `the schedule fixture must succeed: ${await sched.text()}`).toBeTruthy();
	const mine = await request.post(`${API}/api/test/my-work-fixture`);
	expect(mine.ok(), `the My work fixture must succeed: ${await mine.text()}`).toBeTruthy();
	fx = await mine.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page) {
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
}

test('artist_sees_groups_in_order @ci', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	await expect(page.getByRole('heading', { name: 'My work', level: 1 })).toBeVisible();
	await expect(page.getByRole('link', { name: 'My work' })).toHaveAttribute('aria-current', 'page');
	const headings = await page.locator('[data-work-group] h2').allTextContents();
	const names = headings.map((h) => h.replace(/\s*\d+\s*$/, '').trim());
	expect(names[0]).toBe('Late');
	expect(names[1]).toBe('Today');
	expect(names.at(-1)).toBe('Coming up');
	// Each heading carries its count.
	await expect(page.locator('[data-work-group="late"] h2')).toHaveText('Late 1');
	// Work whose start has come but is untouched sits in Today with "Should have started" (L3 ruling):
	// Colour pass (due today) and the two schedule jobs already begun.
	await expect(page.locator('[data-work-group="today"] h2')).toHaveText('Today 3');
	await expect(page.locator('[data-work-group="today"]')).toContainText('Should have started');
	const overdue = page.locator('[data-work-group="late"]');
	await expect(overdue).toContainText('Concept boards');
	await expect(overdue).toContainText('1 day late');
	await expect(page.locator('[data-work-group="today"]')).toContainText('Colour pass');
	await expect(page.locator('[data-work-group="today"]')).toContainText('due today');
	// A dot between two phrases always has its space before it ("11–19 Dec · starts today", never "Dec· starts").
	expect(await page.locator('main').innerText()).not.toMatch(/[^\s]·/);
	// The agreed client date is worded "client date", and dates are IST.
	await expect(page.getByText('client date').first()).toBeVisible();
	await expect(page.getByText('Dates are IST')).toBeVisible();
	// Nobody else's work is here.
	await expect(page.getByText('Lighting')).toHaveCount(0);
	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations).toEqual([]);
});

// The status is a pill with a dropdown: opening it saves nothing, each choice is one explicit save.
const status = (scope: Locator) => scope.getByRole('combobox', { name: /^Status of/ });
const choose = async (page: Page, scope: Locator, state: string) => {
	await status(scope).click();
	await page.getByRole('option', { name: state, exact: true }).click();
};

test('marks_task_in_progress_and_done @ci', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	// An internal task: a delivery task is never finished here (gate S-1).
	const card = page.locator(`[data-work-item="${fx.tasks.clean_plates}"]`);
	await expect(card).toContainText('task of Retouch');
	await expect(status(card)).toHaveAccessibleName(/, Not started$/);
	await choose(page, card, 'In progress');
	await expect(status(card)).toHaveAccessibleName(/, In progress$/);
	await expect(page.getByText('Status updated')).toBeVisible();
	// The change is real: a reload keeps it.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(status(card)).toHaveAccessibleName(/, In progress$/);
	// Done greys the card and keeps it in place; Hide finished hides it.
	await choose(page, card, 'Done');
	await expect(status(card)).toHaveAccessibleName(/, Done$/);
	await expect(card).toContainText('Done');
	// Finished work is folded to its title and struck through, and stays in place.
	await expect(card.getByRole('heading')).toHaveCSS('text-decoration-line', 'line-through');
	await page.getByLabel('Hide finished').check();
	await expect(card).toHaveCount(0);
	await page.getByLabel('Hide finished').uncheck();
	await expect(card).toBeVisible();
	// An internal milestone can be set too; a review milestone has no dropdown.
	const colour = page.locator(`[data-work-item="${fx.milestones.colour_pass}"]`);
	await choose(page, colour, 'In progress');
	await expect(status(colour)).toHaveAccessibleName(/, In progress$/);
	const review = page.locator('[data-work-item]', { hasText: 'Layout review' });
	await expect(status(review)).toHaveCount(0);
	await expect(review).toContainText('Not started');
});

test('delivery_item_links_to_delivery_page', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	const card = page.locator(`[data-work-item="${fx.tasks.master_export}"]`);
	// The row's one real action is a visible button, with the reason Done is not set by hand.
	await expect(card.getByTestId('done-hint')).toHaveText('Done when the files are delivered');
	const link = card.getByRole('link', { name: /^Add final files/ });
	await expect(link).toHaveAttribute('href', `/projects/${fx.project}/delivery`);
	await link.click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.project}/files#finals$`));
	// The review milestone leads to the versions.
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const review = page.locator('[data-work-item]', { hasText: 'Layout review' });
	await expect(review.getByRole('link', { name: /^Versions/ })).toHaveAttribute(
		'href',
		`/projects/${fx.project}/versions`
	);
});

test('phone_375_no_horizontal_scroll', async ({ page }) => {
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, fx.artist_email);
	await open(page);
	await expect(page.locator('[data-work-item]').first()).toBeVisible();
	const overflow = await page.evaluate(
		() => document.documentElement.scrollWidth - document.documentElement.clientWidth
	);
	expect(overflow).toBeLessThanOrEqual(0);
	// The status pill is visible and inside the width.
	await expect(status(page.locator('[data-work-item]').first())).toBeVisible();
});

test('keyboard_status_dropdown_saves_only_on_activation', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	const card = page.locator(`[data-work-item="${fx.tasks.clean_plates}"]`);
	const puts: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'PUT' && r.url().includes('/status')) puts.push(r.url());
	});
	await status(card).focus();
	// Opening the list and moving through it saves nothing: only choosing does.
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('ArrowUp');
	expect(puts).toEqual([]);
	await page.keyboard.press('Escape');
	await expect(status(card)).toHaveAccessibleName(/, Not started$/);
	expect(puts).toEqual([]);
	await page.keyboard.press('Enter');
	await expect(page.getByRole('option', { name: 'In progress', exact: true })).toBeVisible();
	await page.keyboard.press('ArrowDown');
	await page.keyboard.press('Enter');
	await expect(status(card)).toHaveAccessibleName(/, In progress$/);
	await expect(page.getByText('Status updated')).toBeVisible();
	expect(puts).toHaveLength(1);
});

test('lead_with_nothing_assigned_sees_the_empty_state', async ({ page }) => {
	// A lead has a My work page too (empty here: nothing is assigned to them).
	await signInAs(page, leadEmail);
	await open(page);
	await expect(page.getByTestId('my-work-empty')).toContainText('Nothing assigned to you right now.');
});
