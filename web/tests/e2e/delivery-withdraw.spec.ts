/**
 * Taking back released finals (Plan 3B D11, Task 12), honest release wording, and the download
 * rights of the built-in Freelancer role before release (D13).
 *
 * The released final comes from `POST /api/test/decisions-fixture {state: 'released_final'}`
 * (one ready master, "Master film", released by the project's Lead). Nothing here downloads an
 * object, so the suite runs on either store.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type PlaywrightWorkerArgs } from '@playwright/test';
import { API, WEB } from './stack';

type Playwright = PlaywrightWorkerArgs['playwright'];

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });
test.use({ channel: 'chrome' });

interface Seed {
	admin_email: string;
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	await page.context().clearCookies();
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

const delivery = () => `/projects/${seed.project_visible}/delivery`;

/** A final released to the client on the visible project. Returns its version id. */
async function releasedFinal(page: Page): Promise<string> {
	const res = await page.request.post(`${API}/api/test/decisions-fixture`, {
		data: { project_id: seed.project_visible, state: 'released_final' }
	});
	expect(res.ok(), 'the released_final fixture').toBeTruthy();
	return (await res.json()).version_id;
}

/** As the lead: withdraw the released final through the API (for tests about what follows). */
async function withdrawByApi(page: Page, version: string, reason: string) {
	await signInAs(page, seed.lead_email);
	const res = await page.request.post(`/api/projects/${seed.project_visible}/versions/${version}/withdraw`, { data: { reason } });
	expect(res.status()).toBe(204);
}

const REASON = 'The colour grade was the wrong one; a corrected master follows.';

test('lead_withdraws_a_release_and_the_client_loses_the_download', async ({ page }) => {
	await releasedFinal(page);
	// Before: the client has a Download button.
	await signInAs(page, seed.client_email);
	await open(page, delivery());
	await expect(page.getByTestId('final-item').filter({ hasText: 'Master film' }).getByRole('button', { name: /Download/ })).toBeVisible();

	await signInAs(page, seed.lead_email);
	await open(page, delivery());
	const version = page.getByTestId('final-version').first();
	await expect(version).toContainText('Released to the client');
	const trigger = version.getByRole('button', { name: /Take back/ });
	await trigger.click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('The client sees this reason');
	await dialog.getByLabel(/Reason/).fill(REASON);
	await dialog.getByRole('button', { name: 'Take back from the client' }).click();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(version.getByTestId('withdrawn-line')).toContainText(`Taken back on`);
	await expect(version.getByTestId('withdrawn-line')).toContainText(REASON);
	await expect(version.getByRole('button', { name: /Release again/ })).toBeVisible();
	// Frozen: no upload, rename, replace or remove, and it cannot be deleted.
	await expect(version.getByTestId('master-actions')).toHaveCount(0);
	await expect(version.getByTestId('upload-input')).toHaveCount(0);
	await expect(version.getByTestId('delete-final')).toHaveCount(0);
	// Another final version can be started beside the withdrawn one.
	await expect(page.getByRole('button', { name: 'Start another final version' })).toBeVisible();

	await signInAs(page, seed.client_email);
	await open(page, delivery());
	await expect(page.getByRole('button', { name: /Download/ })).toHaveCount(0);
	await expect(page.getByTestId('finals-empty')).toContainText('Your final files will appear here');
	const line = page.getByTestId('withdrawn-final');
	await expect(line).toContainText('Final 1 was taken back by the studio on');
	await expect(line).toContainText(REASON);
	// Clients never read a studio person's name or the file's own name.
	await expect(page.locator('body')).not.toContainText('Lena');
	await expect(page.locator('body')).not.toContainText('master.mp4');
});

test('lead_releases_again', async ({ page }) => {
	const version = await releasedFinal(page);
	await withdrawByApi(page, version, REASON);
	await open(page, delivery());
	const card = page.getByTestId('final-version').first();
	await card.getByRole('button', { name: /Release again/ }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Master film');
	await dialog.getByRole('button', { name: 'Release again' }).click();
	await expect(card).toContainText('Released to the client');
	await expect(card).toContainText('"Final 1"');
	await expect(card.getByTestId('withdrawn-line')).toHaveCount(0);

	await signInAs(page, seed.client_email);
	await open(page, delivery());
	await expect(page.getByRole('heading', { name: 'Final 1' })).toBeVisible();
	await expect(page.getByTestId('withdrawn-final')).toHaveCount(0);
	await expect(page.getByTestId('final-item').getByRole('button', { name: /Download/ })).toBeVisible();
});

test('release_dialog_says_a_release_can_be_taken_back', async ({ page }) => {
	const version = await releasedFinal(page);
	await withdrawByApi(page, version, REASON);
	await open(page, delivery());
	await page.getByTestId('final-version').first().getByRole('button', { name: /Release again/ }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('You can take a release back later; anything the client already downloaded stays with them.');
	await expect(dialog).not.toContainText('cannot be taken back');
	await dialog.getByRole('button', { name: 'Cancel' }).click();
});

test('withdraw_needs_a_reason', async ({ page }) => {
	await releasedFinal(page);
	await signInAs(page, seed.lead_email);
	await open(page, delivery());
	const version = page.getByTestId('final-version').first();
	const trigger = version.getByRole('button', { name: /Take back/ });
	await trigger.click();
	const dialog = page.getByRole('dialog');
	await dialog.getByRole('button', { name: 'Take back from the client' }).click();
	await expect(dialog).toContainText('Tell the client why these files are being taken back.');
	await expect(dialog.getByLabel(/Reason/)).toBeFocused();
	// Too long is refused before it is sent.
	await dialog.getByLabel(/Reason/).fill('x'.repeat(301));
	await dialog.getByRole('button', { name: 'Take back from the client' }).click();
	await expect(dialog).toContainText('Keep the reason to 300 characters.');
	// Cancelling changes nothing, and focus returns to the trigger.
	await dialog.getByRole('button', { name: 'Cancel' }).click();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(trigger).toBeFocused();
	await expect(version).toContainText('Released to the client');
	const finals = await (await page.request.get(`/api/projects/${seed.project_visible}/delivery`)).json();
	expect(finals.finals[0].released_at).toBeTruthy();
});

test('artist_sees_no_withdraw_button', async ({ page }) => {
	await releasedFinal(page);
	await signInAs(page, seed.artist_email);
	await open(page, delivery());
	const version = page.getByTestId('final-version').first();
	await expect(version).toContainText('Released to the client');
	await expect(version.getByRole('button', { name: /Take back/ })).toHaveCount(0);
	await expect(version.getByRole('button', { name: /Release/ })).toHaveCount(0);
});

/**
 * Farah, a freelancer with the built-in Freelancer role, invited by the admin and signed in once
 * with the emailed code (so her account is active). Returns her user id.
 */
async function activeFreelancer(playwright: Playwright): Promise<{ id: string; email: string }> {
	const email = 'farah@freelance.example';
	const admin = await playwright.request.newContext({ baseURL: WEB });
	expect((await admin.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
	const roles: { id: string; builtin_key?: string }[] = await (await admin.get('/api/admin/roles')).json();
	const freelancer = roles.find((r) => r.builtin_key === 'freelancer');
	expect(freelancer, 'the built-in Freelancer role').toBeTruthy();
	const invited = await admin.post('/api/admin/invitations/studio', {
		data: { display_name: 'Farah', email, role_id: freelancer!.id, is_freelancer: true, access_ends_on: '2031-12-31' }
	});
	expect(invited.status()).toBe(201);
	await admin.dispose();

	const farah = await playwright.request.newContext({ baseURL: WEB });
	const latest = async () => {
		const res = await farah.get(`${API}/api/test/last-email`, { params: { to: email } });
		return res.ok() ? (/(\d{6})/.exec((await res.json()).text)?.[1] ?? null) : null;
	};
	const asked = await farah.post('/api/auth/code/request', { data: { identifier: email, channel: 'email' } });
	expect(asked.status()).toBe(202);
	const { challenge_id } = await asked.json();
	let code: string | null = null;
	for (let i = 0; i < 40 && !code; i++) {
		code = await latest();
		if (!code) await new Promise((r) => setTimeout(r, 250));
	}
	expect(code, 'the sign-in code was emailed').toBeTruthy();
	expect((await farah.post('/api/auth/code/verify', { data: { challenge_id, code } })).status()).toBe(204);
	const me = await (await farah.get('/api/me')).json();
	await farah.dispose();
	return { id: me.user_id, email };
}

test('freelancer_downloads_a_final_before_release', async ({ page, playwright }) => {
	const farah = await activeFreelancer(playwright);
	// The lead puts her on the delivery milestone and starts a final version with one master.
	await signInAs(page, seed.lead_email);
	const base = `/api/projects/${seed.project_visible}`;
	const milestones: { id: string; kind: string }[] = await (await page.request.get(`${base}/milestones`)).json();
	const deliveryMilestone = milestones.find((m) => m.kind === 'delivery')!;
	expect((await page.request.put(`${base}/milestones/${deliveryMilestone.id}/assignees`, { data: { user_ids: [farah.id] } })).status()).toBe(204);
	const started = await page.request.post(`${base}/versions`, { data: { milestone_id: deliveryMilestone.id, kind: 'final' } });
	expect(started.ok()).toBeTruthy();
	const version: string = (await started.json()).id;
	const made = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: version, fixture: 'image', slot_name: 'Hero still' }
	});
	expect(made.ok(), 'final fixture').toBeTruthy();
	const file: string = (await made.json()).file_id;

	await signInAs(page, farah.email);
	await open(page, delivery());
	const card = page.getByTestId('final-version').first();
	await expect(card).toContainText('Not released yet');
	const item = card.getByTestId('final-item').filter({ hasText: 'Hero still' });
	const button = item.getByRole('button', { name: /Download/ });
	await expect(button).toBeVisible();
	// The click asks for a logged link; the API grants it before release.
	const answered = page.waitForResponse((r) => r.url().includes(`/files/${file}/download`) && r.request().method() === 'POST');
	await button.click();
	expect((await answered).status()).toBe(200);
	// She cannot release or take back: that stays with the Lead.
	await expect(card.getByRole('button', { name: /Release/ })).toHaveCount(0);
});

test('delivery_withdraw_axe_clean', async ({ page }) => {
	const version = await releasedFinal(page);
	await signInAs(page, seed.lead_email);
	await open(page, delivery());
	await page.getByTestId('final-version').first().getByRole('button', { name: /Take back/ }).click();
	const open1 = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(open1.violations, 'withdraw dialog').toEqual([]);
	await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
	await withdrawByApi(page, version, REASON);
	for (const email of [seed.lead_email, seed.client_email]) {
		await signInAs(page, email);
		await open(page, delivery());
		const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(results.violations, email).toEqual([]);
	}
});

test('delivery_withdraw_usable_at_375px', async ({ page }) => {
	const version = await releasedFinal(page);
	await withdrawByApi(page, version, `${REASON} ${'Longwordwithoutanyspaces'.repeat(6)}`);
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, seed.client_email);
	await open(page, delivery());
	await expect(page.getByTestId('withdrawn-final')).toBeVisible();
	expect(
		await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
		'client delivery: no horizontal scroll'
	).toBeTruthy();
});
