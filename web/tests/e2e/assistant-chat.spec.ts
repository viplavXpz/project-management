/**
 * The AI helper's chat on screen (Task 2.3): the Ask button, the panel, "Show me", and the
 * admin's switch. The model is the API's scripted fake (`POST /api/test/assistant/script`), so no
 * test calls Google. The seed: Admin Asha, Lead Lena, Artist Arjun; the project is "Alpha".
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { openMore, isPhone, mainNav } from './nav';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 420_000 });

interface Seed {
	admin_email: string;
	lead_email: string;
	artist_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

/** Switch the helper on for the studio, as the Admin (the settings API). */
async function switchOn(page: Page) {
	await signInAs(page, seed.admin_email);
	const res = await page.request.put('/api/assistant/settings', {
		data: { enabled: true, daily_messages: 100, monthly_tokens: 20_000_000 }
	});
	expect(res.status(), await res.text()).toBe(200);
}

/** What the fake model says next, in order. */
async function script(page: Page, replies: object[]) {
	const res = await page.request.post(`${API}/api/test/assistant/script`, { data: { replies, reset: true } });
	expect(res.ok(), 'script the fake model').toBeTruthy();
}

/** The Ask button: the sidebar foot's "Ask" row (More's on a phone), or the quiet "Ask the helper" of a top bar. */
const ASK_NAME = /^Ask(?: the helper)?$/;

/** Press Ask where the person finds it: the sidebar's foot, and in More on a phone. */
async function pressAsk(page: Page) {
	if (isPhone(page)) await openMore(page);
	await page.getByRole('button', { name: ASK_NAME }).click();
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

async function ask(page: Page, text: string) {
	await page.getByRole('textbox', { name: 'Your question' }).fill(text);
	await page.getByRole('button', { name: 'Send', exact: true }).click();
}

const ADD_FILES = [
	{ tool_calls: [{ name: 'pick_guide', args: { id: 'add-files' } }] },
	{ text: 'Adding files takes a few steps. I can walk you through it.' }
];

async function axeClean(page: Page, what: string) {
	const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(axe.violations, `${what}: ${JSON.stringify(axe.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))}`).toEqual([]);
}

test('ask how to add files, press Show me, and the walk-through starts @ci', async ({ page }) => {
	await switchOn(page);
	await script(page, ADD_FILES);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/versions`);

	const button = page.getByRole('button', { name: ASK_NAME });
	await expect(button).toBeVisible();
	await button.click();
	const panel = page.getByTestId('ask-panel');
	await expect(panel).toBeVisible();
	await expect(panel.getByTestId('ask-here')).toHaveText("You're on Alpha · Versions");

	await ask(page, 'how do I add files');
	await expect(panel.getByText('Adding files takes a few steps.')).toBeVisible();
	await panel.getByRole('button', { name: /^Show me/ }).click();

	// The panel closes and the walk-through is on screen, on its first step.
	await expect(panel).toHaveCount(0);
	const note = page.getByRole('dialog', { name: 'Add files for client review', exact: true });
	await expect(note).toBeVisible();
	await expect(note).toContainText('1 of');
});

test('the panel and the conversation survive going to another page @ci', async ({ page }) => {
	await switchOn(page);
	await script(page, [{ text: 'The Files tab holds everything uploaded.' }]);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);

	await pressAsk(page);
	const panel = page.getByTestId('ask-panel');
	await expect(panel.getByTestId('ask-here')).toHaveText("You're on Alpha · Overview");
	await ask(page, 'where are the files');
	await expect(panel.getByText('The Files tab holds everything uploaded.')).toBeVisible();

	// A client-side move to another tab: same panel, same words, a new first line.
	await page.getByRole('link', { name: 'Files', exact: true }).first().click();
	await expect(page).toHaveURL(/\/files$/);
	await expect(panel).toBeVisible();
	await expect(panel.getByText('The Files tab holds everything uploaded.')).toBeVisible();
	await expect(panel.getByTestId('ask-here')).toHaveText("You're on Alpha · Files");

	// The slash key opens it again after closing, when focus is not in a field.
	await panel.getByRole('button', { name: 'Close Ask' }).click();
	await expect(panel).toHaveCount(0);
	await page.locator('main').click({ position: { x: 5, y: 5 } });
	await page.keyboard.press('/');
	await expect(panel).toBeVisible();
	await expect(page.getByRole('textbox', { name: 'Your question' })).toBeFocused();
});

test('a freelancer sees no Ask button, whatever their role', async ({ page }) => {
	await switchOn(page);
	const made = await page.request.post(`${API}/api/test/assistant/make-freelancer`, { data: { email: seed.artist_email } });
	expect(made.status()).toBe(204);
	await signInAs(page, seed.artist_email);
	await open(page, '/');
	const status = await page.request.get('/api/assistant/status');
	expect(await status.json()).toEqual({ available: false, reason: 'freelancer' });
	await expect(mainNav(page)).toBeVisible();
	await expect(page.getByRole('button', { name: ASK_NAME })).toHaveCount(0);
});

test('an artist who is not a freelancer sees Ask, and nobody sees it while the helper is off', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	await open(page, '/');
	await expect(mainNav(page)).toBeVisible();
	await expect(page.getByRole('button', { name: ASK_NAME })).toHaveCount(0);

	await switchOn(page);
	await signInAs(page, seed.artist_email);
	await open(page, '/');
	await expect(page.getByRole('button', { name: ASK_NAME })).toBeVisible();
});

test('on a phone the panel is a bottom sheet @ci', async ({ page }) => {
	await switchOn(page);
	await script(page, [{ text: 'Open the project, then Versions.' }]);
	await signInAs(page, seed.lead_email);
	await page.setViewportSize({ width: 375, height: 812 });
	await open(page, `/projects/${seed.project_visible}`);
	await pressAsk(page);
	const panel = page.getByTestId('ask-panel');
	await expect(panel).toBeVisible();
	const box = (await panel.boundingBox())!;
	// The page's own width: a desktop browser keeps 15 px for its scrollbar, a phone does not.
	const screen = await page.evaluate(() => document.documentElement.getBoundingClientRect().width);
	expect(Math.round(box.width), 'as wide as the page').toBe(Math.round(screen));
	expect(Math.round(box.y + box.height), 'sits on the bottom edge').toBe(812);
	expect(Math.round(box.x), 'starts at the left edge').toBe(0);
	expect(box.height, 'leaves the page above it').toBeLessThan(700);
	expect(box.y).toBeGreaterThan(100);
	await ask(page, 'where do I start');
	await expect(panel.getByText('Open the project, then Versions.')).toBeVisible();
	await axeClean(page, 'the panel on a phone');
});

test('the panel is accessible on a laptop, with a walk-through offer', async ({ page }) => {
	await switchOn(page);
	await script(page, ADD_FILES);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/versions`);
	await pressAsk(page);
	await axeClean(page, 'the empty panel');
	await ask(page, 'how do I add files');
	await expect(page.getByRole('button', { name: /^Show me/ })).toBeVisible();
	await axeClean(page, 'the panel with an answer');
});

test('an admin turns the helper off in Settings > AI helper, and the Ask button goes', async ({ page }) => {
	await switchOn(page);
	// Settings' sidebar foot is the account row alone (no Ask row there), so the button is looked for on the app's pages.
	await open(page, '/');
	await expect(page.getByRole('button', { name: ASK_NAME })).toBeVisible();
	await open(page, '/settings/ai-helper');
	const section = page.getByTestId('ai-helper');
	await expect(section).toBeVisible();
	await expect(section.getByTestId('ai-use')).toContainText('of $12 limit');
	await axeClean(page, 'Settings > AI helper');

	// A figure out of range is refused before anything is sent.
	await section.getByLabel('Messages per person per day').fill('0');
	await section.getByRole('button', { name: 'Save' }).click();
	await expect(section.getByText('Enter a whole number from 1 to 1,000.')).toBeVisible();

	await section.getByLabel('Messages per person per day').fill('40');
	await section.getByRole('switch').uncheck();
	await section.getByRole('button', { name: 'Save' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Saved' })).toBeVisible();
	await open(page, '/');
	await expect(mainNav(page)).toBeVisible();
	await expect(page.getByRole('button', { name: ASK_NAME })).toHaveCount(0);
	const settings = await (await page.request.get('/api/assistant/settings')).json();
	expect(settings).toMatchObject({ enabled: false, daily_messages: 40, monthly_tokens: 20_000_000 });
});

test('the slash key does not open the panel over a walk-through or a dialog', async ({ page }) => {
	await switchOn(page);
	await script(page, ADD_FILES);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/versions`);
	await pressAsk(page);
	await ask(page, 'how do I add files');
	await page.getByTestId('ask-panel').getByRole('button', { name: /^Show me/ }).click();
	const note = page.getByRole('dialog', { name: 'Add files for client review', exact: true });
	await expect(note).toBeVisible();
	await note.getByRole('button', { name: 'Next', exact: true }).focus();
	await page.keyboard.press('/');
	await expect(page.getByTestId('ask-panel')).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(note).toHaveCount(0);

	// A kit dialog: focus on a button inside it.
	await signInAs(page, seed.admin_email);
	await open(page, '/settings/people');
	await page.getByRole('button', { name: 'Invite', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Invite someone' });
	await expect(dialog).toBeVisible();
	await dialog.getByRole('button').first().focus();
	await page.keyboard.press('/');
	await expect(page.getByTestId('ask-panel')).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(dialog).toHaveCount(0);

	// With the panel already open, the slash key puts the cursor back in the question box.
	// (Settings' sidebar foot has no Ask row: back to an app page first.)
	await open(page, '/');
	await pressAsk(page);
	await page.getByRole('button', { name: 'Close Ask' }).focus();
	await page.keyboard.press('/');
	await expect(page.getByRole('textbox', { name: 'Your question' })).toBeFocused();
});

// ---- Task 3.3: the change card on screen

/** The ids a scripted change call needs: Alpha's Modelling milestone and Arjun's user id. */
async function alphaIds(page: Page) {
	const project = seed.project_visible;
	const list: { id: string; name: string }[] = await (await page.request.get(`/api/projects/${project}/milestones`)).json();
	const people: { user_id: string; name: string }[] = await (await page.request.get(`/api/projects/${project}/assignable-people`)).json();
	return {
		project,
		modelling: list.find((m) => m.name === 'Modelling')!.id,
		arjun: people.find((p) => p.name.startsWith('Arjun'))!.user_id
	};
}

async function cardScript(page: Page, calls: object[]) {
	await script(page, [{ text: 'Doing that now.', tool_calls: calls }]);
}

test('a card applies when confirmed, and the project page shows it @ci', async ({ page }) => {
	await switchOn(page);
	await signInAs(page, seed.lead_email);
	const ids = await alphaIds(page);
	await cardScript(page, [
		{ name: 'assign_people', args: { project_id: ids.project, milestone_id: ids.modelling, user_ids: [ids.arjun] } },
		{ name: 'send_plan', args: { project_id: ids.project } }
	]);
	await open(page, `/projects/${ids.project}`);
	await pressAsk(page);
	await ask(page, 'Set up Alpha with Arjun on modelling and send the plan');

	const panel = page.getByTestId('ask-panel');
	const card = panel.getByRole('group', { name: 'Ready to apply (2 changes)' });
	await expect(card).toBeVisible();
	await expect(card.getByTestId('card-line')).toHaveCount(2);
	await expect(card.getByRole('checkbox', { name: /Arjun.*Modelling/ })).toBeChecked();
	await expect(card.getByText('The client is notified')).toBeVisible();
	await axeClean(page, 'the card');

	await card.getByRole('button', { name: 'Confirm all' }).click();
	await expect(card.getByTestId('card-result')).toHaveText(['Done', 'Done']);
	await expect(card.getByRole('button', { name: 'Confirm all' })).toHaveCount(0);
	await expect(card.getByTestId('card-announce')).toHaveText('2 done.');

	// The page behind shows what changed.
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await expect(page.getByRole('button', { name: /Arjun.*change People on/ })).toBeVisible();
});

test('unticking leaves a line out, Edit opens its page, Cancel ends the card, and it fits a phone', async ({ page }) => {
	await switchOn(page);
	await signInAs(page, seed.lead_email);
	const ids = await alphaIds(page);
	const calls = [
		{ name: 'assign_people', args: { project_id: ids.project, milestone_id: ids.modelling, user_ids: [ids.arjun] } },
		{ name: 'send_plan', args: { project_id: ids.project } }
	];
	await page.setViewportSize({ width: 375, height: 812 });
	await cardScript(page, calls);
	await open(page, `/projects/${ids.project}`);
	await pressAsk(page);
	await ask(page, 'assign and send');
	const panel = page.getByTestId('ask-panel');
	const card = panel.getByRole('group', { name: 'Ready to apply (2 changes)' });
	await expect(card).toBeVisible();

	// Nothing sideways on a phone.
	const box = (await card.boundingBox())!;
	const screen = await page.evaluate(() => document.documentElement.getBoundingClientRect().width);
	expect(box.x + box.width).toBeLessThanOrEqual(screen);
	await axeClean(page, 'the card on a phone');

	// Edit with two lines offers each line's page.
	await card.getByRole('button', { name: 'Edit', exact: true }).click();
	await expect(card.getByRole('link', { name: 'Open the page for this change' })).toHaveCount(2);

	// Untick the plan: only the people change goes.
	await card.getByRole('checkbox', { name: /Send Alpha's plan/ }).uncheck();
	await card.getByRole('button', { name: 'Confirm all' }).click();
	await expect(card.getByTestId('card-result').first()).toHaveText('Done');
	await expect(card.getByTestId('card-result')).toHaveCount(2);
	await expect(card.getByTestId('card-result').nth(1)).toContainText('Not applied');
	const plan = await (await page.request.get(`/api/projects/${ids.project}`)).json();
	expect(JSON.stringify(plan)).not.toContain('"plan_status":"sent"');

	// A second card, cancelled: nothing changes, and it reads as cancelled.
	await cardScript(page, [calls[1]]);
	await ask(page, 'send the plan');
	const second = panel.getByRole('group', { name: 'Ready to apply (1 change)' });
	await expect(second).toBeVisible();
	await second.getByRole('button', { name: 'Cancel' }).click();
	await expect(second).toContainText('Cancelled. Nothing was changed.');
	await expect(second.getByRole('button', { name: 'Confirm all' })).toHaveCount(0);
});

test('a new project is never a card: the helper drafts it and hands it to the Create screen', async ({ page }) => {
	await switchOn(page);
	await signInAs(page, seed.admin_email);
	await script(page, [
		{ tool_calls: [{ name: 'draft_project', args: { company: 'Kestrel Films', name: 'Gamma film', delivery_date: '2030-03-29' } }] },
		{ text: 'I drafted Gamma film for Kestrel Films. Review it and press Create.' }
	]);
	await open(page, '/');
	await pressAsk(page);
	await ask(page, 'make a project called Gamma film for Kestrel Films, delivery 29 March 2030');
	const panel = page.getByTestId('ask-panel');
	await expect(panel).toContainText('I drafted Gamma film');
	await expect(panel.getByRole('group', { name: /Ready to apply/ })).toHaveCount(0);
	const handOver = panel.getByTestId('ask-draft');
	await expect(handOver).toHaveText('Review and create');
	await handOver.click();
	await expect(page).toHaveURL(/\/projects\/new\?draft=[0-9a-f-]{36}$/);
	await expect(page.getByLabel('Project name')).toHaveValue('Gamma film');
});
