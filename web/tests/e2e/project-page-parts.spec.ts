/**
 * The parts below the plan on the project page: Settings, People at the client and Brief. The
 * page that mounts them is on another branch, so run these there. Each part has one test id on
 * its section: `project-settings`, `client-people-part`, `project-brief`.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { seed as reseed, signInAs } from './review-helpers';
import { WEB } from './stack';

test.use({ baseURL: WEB });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;
test.beforeEach(async ({ request }) => {
	seed = (await reseed(request)) as Seed;
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

test('Settings: the lead changes the rounds from the page, and the words follow', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const settings = page.getByTestId('project-settings');
	await settings.getByRole('button', { name: /^Change/ }).click();
	await expect(settings.getByLabel('How review rounds are counted')).toBeVisible();
	const rounds = settings.getByLabel(/^Review rounds/);
	await rounds.fill('4');
	await settings.getByRole('button', { name: 'Save these settings' }).click();
	await expect(settings.getByRole('list', { name: 'Settings' })).toContainText('4 review rounds');
});

test('Settings: the old addresses scroll to Settings and open it', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	for (const open_ of ['details', 'sharing', 'media']) {
		await open(page, `/projects/${seed.project_visible}?open=${open_}`);
		const settings = page.getByTestId('project-settings');
		await expect(settings).toBeInViewport();
		await expect(settings.getByRole('button', { name: /^Done/ })).toBeVisible();
	}
});

test('Settings: read-only for someone who may change none of them; the rounds stay in "…"', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	await open(page, `/projects/${seed.project_visible}`);
	await expect(page.getByTestId('project-brief')).toBeVisible();
	// Everyone on the project reads the rules, with nothing to change (round 7, 5.5).
	const settings = page.getByTestId('project-settings');
	await expect(settings).toBeVisible();
	await expect(settings.getByRole('button', { name: /^Change/ })).toHaveCount(0);
	await expect(settings.locator('input, select, textarea')).toHaveCount(0);
	await page.locator('header.ph').getByRole('button', { name: /^More for / }).click();
	await page.getByRole('menuitem', { name: 'Review rounds' }).click();
	await expect(page.getByTestId('side-panel').getByRole('heading', { name: 'Review rounds' })).toBeVisible();
});

test('Brief: the note is shown to the studio, changed, and never reaches the client', async ({ page, browser }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const brief = page.getByTestId('project-brief');
	await brief.getByRole('button', { name: /Add a note|Change the note/ }).click();
	await brief.getByLabel(/Note about the brief/).fill('Warm, slow, no voice-over.');
	await brief.getByRole('button', { name: 'Save note' }).click();
	await expect(brief.getByTestId('brief-note')).toContainText('Warm, slow, no voice-over.');
	await expect(brief.getByTestId('brief-note')).toContainText('For the studio only.');
	// A changed note is not lost without a question.
	await brief.getByRole('button', { name: 'Change the note' }).click();
	await brief.getByLabel(/Note about the brief/).fill('Half a thought');
	await page.getByTestId('project-tab-files').click();
	await expect(page.getByRole('dialog')).toContainText('Leave without saving?');
	await page.getByRole('dialog').getByRole('button', { name: 'Leave without saving' }).click();
	await expect(page).toHaveURL(/\/files$/);

	const ctx = await browser.newContext({ baseURL: WEB });
	const client = await ctx.newPage();
	await signInAs(client, seed.client_email);
	await open(client, `/projects/${seed.project_visible}`);
	await expect(client.getByText('voice-over')).toHaveCount(0);
	const res = await client.request.get(`/api/projects/${seed.project_visible}`);
	expect(await res.text()).not.toContain('voice-over');
	await ctx.close();
});

test('People at the client: Add a person opens the invitation', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const part = page.getByTestId('client-people-part');
	await part.getByRole('button', { name: 'Add a person' }).click();
	await expect(page.getByRole('dialog', { name: /^Invite someone to / })).toBeVisible();
});

test('the three parts pass the accessibility check', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByTestId('project-settings').getByRole('button', { name: /^Change/ }).click();
	const result = await new AxeBuilder({ page })
		.include('[data-testid="project-settings"]')
		.include('[data-testid="project-brief"]')
		.include('[data-testid="client-people-part"]')
		.analyze();
	expect(result.violations).toEqual([]);
});
