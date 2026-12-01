import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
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

test('artist_sees_groups_in_order', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	await expect(page.getByRole('heading', { name: 'My work', level: 1 })).toBeVisible();
	await expect(page.getByRole('link', { name: 'My work' })).toHaveAttribute('aria-current', 'page');
	const headings = await page.locator('[data-work-group] h2').allTextContents();
	const names = headings.map((h) => h.replace(/\s*\d+\s*$/, '').trim());
	expect(names[0]).toBe('Overdue');
	expect(names[1]).toBe('Today');
	expect(names.at(-1)).toBe('Later');
	// Each heading carries its count.
	await expect(page.getByTestId('count-overdue')).toHaveText('1');
	await expect(page.getByTestId('count-today')).toHaveText('1');
	const overdue = page.locator('[data-work-group="overdue"]');
	await expect(overdue).toContainText('Concept boards');
	await expect(overdue).toContainText('1 day overdue');
	await expect(page.locator('[data-work-group="today"]')).toContainText('Colour pass');
	await expect(page.locator('[data-work-group="today"]')).toContainText('due today');
	// The agreed client date is worded "client date", and dates are IST.
	await expect(page.getByText('◆ client date').first()).toBeVisible();
	await expect(page.getByText('Dates are IST')).toBeVisible();
	// Nobody else's work is here.
	await expect(page.getByText('Lighting')).toHaveCount(0);
	const axe = await new AxeBuilder({ page }).analyze();
	expect(axe.violations).toEqual([]);
});

test('marks_task_in_progress_and_done', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	// An internal task: a delivery task is never finished here (gate S-1).
	const card = page.locator(`[data-work-item="${fx.tasks.clean_plates}"]`);
	await expect(card).toContainText('Task of Retouch');
	const group = card.getByRole('radiogroup').or(card.locator('fieldset'));
	await expect(group.getByLabel('Not started')).toBeChecked();
	await group.getByLabel('In progress').click();
	await expect(group.getByLabel('In progress')).toBeChecked();
	await expect(page.getByText('Status updated')).toBeVisible();
	// The change is real: a reload keeps it.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(card.getByLabel('In progress')).toBeChecked();
	// Done greys the card and keeps it in place; Hide finished hides it.
	await card.getByLabel('Done').click();
	await expect(card.getByLabel('Done')).toBeChecked();
	await expect(card).toContainText('Done');
	await expect(card).toHaveCSS('opacity', '0.7');
	await page.getByLabel('Hide finished').check();
	await expect(card).toHaveCount(0);
	await page.getByLabel('Hide finished').uncheck();
	await expect(card).toBeVisible();
	// An internal milestone can be set too; a review milestone has no buttons.
	const colour = page.locator(`[data-work-item="${fx.milestones.colour_pass}"]`);
	await colour.getByLabel('In progress').click();
	await expect(colour.getByLabel('In progress')).toBeChecked();
	const review = page.locator('[data-work-item]', { hasText: 'Layout review' });
	await expect(review.getByLabel('In progress')).toHaveCount(0);
	await expect(review).toContainText('Status: Not started');
});

test('delivery_item_links_to_delivery_page', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	const card = page.locator(`[data-work-item="${fx.tasks.master_export}"]`);
	const link = card.getByRole('link', { name: 'Upload masters' });
	await expect(link).toHaveAttribute('href', `/projects/${fx.project}/delivery`);
	await link.click();
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.project}/delivery$`));
	// The review milestone leads to the versions.
	await page.goto('/my-work');
	await page.locator('html[data-hydrated]').waitFor();
	const review = page.locator('[data-work-item]', { hasText: 'Layout review' });
	await expect(review.getByRole('link', { name: 'Versions' })).toHaveAttribute(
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
	// The status buttons are at least 44 px tall.
	const box = await page.locator('[data-work-item] fieldset label').first().boundingBox();
	expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
});

test('keyboard_status_radio_group', async ({ page }) => {
	await signInAs(page, fx.artist_email);
	await open(page);
	const card = page.locator(`[data-work-item="${fx.tasks.clean_plates}"]`);
	await card.getByLabel('Not started').focus();
	await page.keyboard.press('ArrowRight');
	await expect(card.getByLabel('In progress')).toBeChecked();
	await expect(card.getByLabel('In progress')).toBeFocused();
	await expect(page.getByText('Status updated')).toBeVisible();
	await page.keyboard.press('ArrowRight');
	await expect(card.getByLabel('Done')).toBeChecked();
	await page.keyboard.press('ArrowLeft');
	await expect(card.getByLabel('In progress')).toBeChecked();
});

test('lead_with_nothing_assigned_sees_the_empty_state', async ({ page }) => {
	// A lead has a My work page too (empty here: nothing is assigned to them).
	await signInAs(page, leadEmail);
	await open(page);
	await expect(page.getByTestId('my-work-empty')).toHaveText('Nothing assigned to you right now.');
});
