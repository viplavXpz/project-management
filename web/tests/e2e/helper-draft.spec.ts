/**
 * The helper drafts whole projects (AI helper plan, Phase 3): a description on the Create screen,
 * or a request in the Ask panel, becomes a draft the helper fills in; the screen opens it by its id
 * (the address holds nothing else), marks what the helper filled in, and nothing is created until
 * the person presses Create. The model is the API's scripted fake (`POST /api/test/assistant/script`),
 * so no test calls Google. The seed: Admin, Lead Artist, the client Kestrel Films, the usual
 * template "3D product video".
 *
 * From web/:  npx playwright test helper-draft
 */
import { expect, test, type Page } from '@playwright/test';
import { isPhone, openMore } from './nav';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 240_000 });

interface Seed {
	admin_email: string;
	lead_email: string;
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

/** Switch the helper on for the studio, as the Admin. */
async function switchOn(page: Page) {
	await signInAs(page, seed.admin_email);
	const res = await page.request.put('/api/assistant/settings', { data: { enabled: true, daily_messages: 100, monthly_tokens: 20_000_000 } });
	expect(res.status(), await res.text()).toBe(200);
}

/** What the fake model says next, in order. */
async function script(page: Page, replies: object[]) {
	const res = await page.request.post(`${API}/api/test/assistant/script`, { data: { replies, reset: true } });
	expect(res.ok(), 'script the fake model').toBeTruthy();
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

const projectId = (page: Page) => /\/projects\/([0-9a-f-]{36})$/.exec(page.url())?.[1] ?? '';

test('a described project is drafted, marked, checked and created @ci', async ({ page }) => {
	await switchOn(page);
	await script(page, [
		{ tool_calls: [{ name: 'draft_project', args: { company: 'Kestrel Films', name: 'Spring film', delivery_date: '2030-03-29' } }] },
		{ text: 'I drafted Spring film for Kestrel Films, delivering Fri 29 Mar 2030, from your usual template. Check it and press Create.' }
	]);
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new');

	const box = page.getByRole('textbox', { name: 'Describe the project' });
	await expect(box).toBeVisible();
	await box.fill('Spring film for Kestrel Films, deliver 29 March 2030.');
	await page.getByRole('button', { name: 'Fill in the draft' }).click();

	// The draft opens by its id alone; the helper's words and its marks are there.
	await expect(page).toHaveURL(/\/projects\/new\?draft=[0-9a-f-]{36}$/);
	await expect(page.getByTestId('describe-reply')).toContainText('I drafted Spring film');
	await expect(page.getByLabel('Project name')).toHaveValue('Spring film');
	await expect(page.getByRole('combobox', { name: 'Company', exact: true })).toHaveValue('Kestrel Films');
	await expect(page.getByTestId('helper-note')).toContainText('The helper filled in the parts marked');
	for (const field of ['company', 'name', 'delivery_date']) {
		await expect(page.locator(`[data-testid="helper-mark"][data-field="${field}"]`)).toBeVisible();
	}
	// The studio's usual is assumed, and said so: not marked as the helper's.
	await expect(page.getByTestId('draft-settings')).toContainText('3 review rounds included (usual)');
	await expect(page.locator('[data-testid="helper-mark"][data-field="round_limit"]')).toHaveCount(0);
	await expect(page.getByTestId('create-note')).toHaveText('The client is told nothing until you send the plan.');

	// A value the person changes is theirs: its mark goes.
	await page.getByLabel('Project name').fill('Spring launch film');
	await expect(page.locator('[data-testid="helper-mark"][data-field="name"]')).toHaveCount(0);

	// Nothing exists before Create.
	const before = await page.request.get('/api/projects');
	expect(JSON.stringify(await before.json())).not.toContain('Spring launch film');

	const [req] = await Promise.all([
		page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/api/projects/draft')),
		page.getByRole('button', { name: 'Create project' }).click()
	]);
	expect(req.postDataJSON().helper_draft_id).toMatch(/^[0-9a-f-]{36}$/);
	await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
	const res = await page.request.get(`/api/projects/${projectId(page)}`);
	expect(res.ok()).toBeTruthy();
	expect((await res.json()).name).toBe('Spring launch film');
});

test('the Ask panel hands a draft over to the Create screen @ci', async ({ page }) => {
	await switchOn(page);
	await script(page, [
		{ tool_calls: [{ name: 'draft_project', args: { company: 'Kestrel Films', name: 'Autumn film' } }] },
		{ text: 'Which day is the delivery?' }
	]);
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	if (isPhone(page)) await openMore(page);
	await page.getByRole('button', { name: /^Ask(?: the helper)?$/ }).click();
	await page.getByRole('textbox', { name: 'Your question' }).fill('Set up Autumn film for Kestrel Films');
	await page.getByRole('button', { name: 'Send', exact: true }).click();

	const panel = page.getByTestId('ask-panel');
	await expect(panel).toContainText('Which day is the delivery?');
	const handOver = panel.getByTestId('ask-draft');
	await expect(handOver).toHaveText('Open the draft');
	await expect(handOver).toHaveAttribute('href', /^\/projects\/new\?draft=[0-9a-f-]{36}$/);
	await handOver.click();

	await expect(page).toHaveURL(/\/projects\/new\?draft=[0-9a-f-]{36}$/);
	await expect(page.getByLabel('Project name')).toHaveValue('Autumn film');
	await expect(page.locator('[data-testid="helper-mark"][data-field="name"]')).toBeVisible();
	await expect(page.getByTestId('create-note')).toHaveText('Still needed: a delivery date.');
});

/** The draft in the address. */
const draftId = (page: Page) => new URL(page.url()).searchParams.get('draft') ?? '';

for (const [width, viewport] of [
	['a laptop', { width: 1280, height: 800 }],
	['a 390px phone', { width: 390, height: 844 }]
] as const) {
	test.describe(`on ${width}`, () => {
		test.use({ viewport });

		test('a follow-up changes the same draft and keeps what the person changed @ci', async ({ page }) => {
			await switchOn(page);
			await script(page, [
				{ tool_calls: [{ name: 'draft_project', args: { company: 'Kestrel Films', name: 'Spring film', delivery_date: '2030-03-29' } }] },
				{ text: 'I drafted Spring film.' },
				{ tool_calls: [{ name: 'draft_project', args: { delivery_date: '2030-04-05', milestone_changes: [{ action: 'add', milestone: 'Grade', after: 'Lighting' }] } }] },
				{ text: 'It now delivers Fri 5 Apr 2030, with Grade after Lighting.' }
			]);
			await signInAs(page, seed.lead_email);
			await open(page, '/projects/new');
			await page.getByRole('textbox', { name: 'Describe the project' }).fill('Spring film for Kestrel Films, deliver 29 March 2030.');
			await page.getByRole('button', { name: 'Fill in the draft' }).click();
			await expect(page.getByTestId('describe-reply')).toContainText('I drafted Spring film');
			await expect(page).toHaveURL(/\?draft=/);
			const id = draftId(page);

			// By hand: the name, a milestone, and someone at the client.
			await page.getByLabel('Project name').fill('Spring launch film');
			await page.getByLabel('Name of Layout review').fill('First look');
			await page.getByLabel('Person 1 name').fill('Maya Shah');
			await page.getByLabel('Person 1 email or WhatsApp number').fill('maya@kestrel.example');

			await page.getByRole('textbox', { name: 'Describe the project' }).fill('Deliver 5 April and add Grade after Lighting.');
			await page.getByRole('button', { name: 'Update the draft' }).click();
			await expect(page.getByTestId('describe-reply')).toContainText('It now delivers Fri 5 Apr 2030');
			expect(draftId(page)).toBe(id);
			await expect(page.getByLabel('Project name')).toHaveValue('Spring launch film');
			await expect(page.getByLabel('Person 1 email or WhatsApp number')).toHaveValue('maya@kestrel.example');
			await expect(page.locator('[data-testid="helper-mark"][data-field="delivery_date"]')).toBeVisible();
			await expect(page.locator('[data-testid="helper-mark"][data-field="name"]')).toHaveCount(0);
			const plan = () => page.getByTestId('draft-row').evaluateAll((all) => all.map((r) => (r as HTMLElement).dataset.name));
			await expect.poll(plan).toEqual(['First look', 'Lighting', 'Grade', 'Final delivery']);

			// The address opens what is on the screen, hand edits included.
			await page.getByLabel('Project name').fill('Spring launch film two');
			await expect.poll(async () => (await (await page.request.get(`/api/projects/draft/${id}`)).json()).draft.name).toBe('Spring launch film two');
			await page.reload();
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByLabel('Project name')).toHaveValue('Spring launch film two');
			await expect.poll(plan).toEqual(['First look', 'Lighting', 'Grade', 'Final delivery']);

			await page.getByRole('button', { name: 'Create project' }).click();
			await expect(page).toHaveURL(/\/projects\/[0-9a-f-]{36}$/);
			const made = await (await page.request.get(`/api/projects/${projectId(page)}/milestones`)).json();
			expect(made.map((m: { name: string }) => m.name)).toEqual(['First look', 'Lighting', 'Grade', 'Final delivery']);
			expect(made[3].planned_end).toBe('2030-04-05');
		});
	});
}

test('the Ask panel changes the draft on the page in place, with one link to it', async ({ page }) => {
	await switchOn(page);
	await script(page, [
		{ tool_calls: [{ name: 'draft_project', args: { company: 'Kestrel Films', name: 'Autumn film', delivery_date: '2030-03-29' } }] },
		{ text: 'Drafted Autumn film.' },
		{ tool_calls: [{ name: 'draft_project', args: { round_limit: 2 } }] },
		{ text: 'Two review rounds now.' },
		{ tool_calls: [{ name: 'draft_project', args: { new_project: true, company: 'Kestrel Films', name: 'Winter film', delivery_date: '2030-05-31' } }] },
		{ text: 'A second draft: Winter film.' }
	]);
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	const panel = page.getByTestId('ask-panel');
	const askPanel = async () => {
		if (await panel.isVisible()) return;
		if (isPhone(page)) await openMore(page);
		await page.getByRole('button', { name: /^Ask(?: the helper)?$/ }).click();
	};
	const say = async (text: string) => {
		await askPanel();
		await page.getByRole('textbox', { name: 'Your question' }).fill(text);
		await page.getByRole('button', { name: 'Send', exact: true }).click();
	};
	await say('Set up Autumn film for Kestrel Films, deliver 29 March 2030');
	await panel.getByRole('link', { name: 'Review and create' }).click();
	await expect(page.getByLabel('Project name')).toHaveValue('Autumn film');
	const id = draftId(page);
	await page.getByLabel('Project name').fill('Autumn launch film');

	await say('Two review rounds');
	await expect(panel).toContainText('Two review rounds now.');
	await expect(panel.getByRole('link', { name: 'Review and create' })).toHaveCount(1);
	await expect(panel.getByTestId('ask-draft-since')).toHaveText('Updated below.');
	await expect(panel.getByTestId('ask-draft-on-page')).toBeVisible();
	await expect(page.getByTestId('draft-settings')).toContainText('2 review rounds included');
	await expect(page.getByLabel('Project name')).toHaveValue('Autumn launch film');
	expect(draftId(page)).toBe(id);

	// Another project is another draft; the one on the page stays as it is.
	await say('Also set up Winter film for Kestrel Films, deliver 31 May 2030');
	await expect(panel).toContainText('A second draft: Winter film.');
	await expect(page.getByLabel('Project name')).toHaveValue('Autumn launch film');
	await panel.getByRole('link', { name: 'Review and create' }).last().click();
	await expect(page.getByLabel('Project name')).toHaveValue('Winter film');
	expect(draftId(page)).not.toBe(id);
});

test('a draft that is not the person’s own does not open', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/projects/new?draft=01a28000-0000-7000-8000-000000000000');
	await expect(page.getByText('That draft could not be opened.')).toBeVisible();
	await expect(page.getByLabel('Project name')).toHaveValue('');
});
