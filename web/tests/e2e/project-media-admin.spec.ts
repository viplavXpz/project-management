import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 8 H5 (D15): an Admin deletes an archived project's media by hand and restores it.
test.use({ baseURL: WEB });

interface Seed {
	admin_email: string;
	lead_email: string;
	project_visible: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

/** What the page sends from now on to an address matching `path`, other than GETs: a press that
 *  only says what is missing must send nothing (round-2, "tests changed" table). */
function writesTo(page: Page, path: RegExp): string[] {
	const seen: string[] = [];
	page.on('request', (r) => {
		if (r.method() !== 'GET' && path.test(new URL(r.url()).pathname)) seen.push(`${r.method()} ${r.url()}`);
	});
	return seen;
}

async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

test('admin_deletes_and_restores_archived_media', async ({ page }) => {
	await signInAs(page, seed.admin_email);
	// A stored file, then the project is archived.
	const file = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, fixture: 'image' }
	});
	expect(file.ok()).toBeTruthy();
	const project = await (await page.request.get(`/api/projects/${seed.project_visible}`)).json();
	expect((await page.request.post(`/api/projects/${seed.project_visible}/archive`)).ok()).toBeTruthy();

	await open(page, `/projects/${seed.project_visible}`);
	const media = page.getByTestId('project-media');
	await expect(media).toContainText('1 file (');
	await media.getByRole('button', { name: "Delete this project's media" }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Its history, comments and decisions stay.');
	const confirm = dialog.getByRole('button', { name: 'Delete media' });
	// Pressed before the name is typed, it says so and deletes nothing (UI audit 23 Dec, no. 76).
	const deletes = writesTo(page, /\/media\/delete$/);
	await confirm.click();
	await expect(dialog.getByRole('alert')).toContainText('exactly as it is written here');
	expect(deletes, 'nothing was sent').toEqual([]);
	const stored = await (await page.request.get(`/api/admin/projects/${seed.project_visible}/media`)).json();
	expect(stored.live_files, 'the file is still stored').toBe(1);
	expect(stored.deleted ?? null).toBeNull();
	await dialog.getByTestId('media-confirm-code').fill(String(project.name).toLowerCase());
	await confirm.click();
	await expect(dialog).toBeHidden();
	await expect(page.getByTestId('toast').filter({ hasText: 'You can restore them for 30 days' })).toBeVisible();
	await expect(media.getByTestId('media-deleted-line')).toContainText('Media deleted on');
	// Gate P-11: the restore day carries its year.
	await expect(media.getByTestId('media-deleted-line')).toContainText(/· Restore until \w{3} \d{1,2} \w{3} \d{4}$/);
	await expect(media).toContainText('No media is stored for this project.');

	await media.getByRole('button', { name: 'Restore media' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'Restored 1 file.' })).toBeVisible();
	await expect(media).toContainText('1 file (');
	await expect(media.getByTestId('media-deleted-line')).toHaveCount(0);
});

test('media_admin_only_for_archived_projects_and_admins', async ({ page, browser }) => {
	await signInAs(page, seed.admin_email);
	await open(page, `/projects/${seed.project_visible}`);
	// Not archived: nothing to delete here.
	await expect(page.getByTestId('project-media')).toHaveCount(0);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/archive`)).ok()).toBeTruthy();

	const lead = await (await browser.newContext({ baseURL: WEB })).newPage();
	await signInAs(lead, seed.lead_email);
	await open(lead, `/projects/${seed.project_visible}`);
	await expect(lead.getByTestId('project-media')).toHaveCount(0);
});
