import { mkdirSync, utimesSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Request, type Response, type Route, type TestInfo } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

// The uploader (Plan 3, Task 16) against real S3-compatible storage. It needs:
//
// - Garage running and initialised: `powershell -File scripts/dev-storage.ps1` (bucket CORS
//   allows http://localhost:5173).
// - The test API on Garage instead of the in-memory store: STORAGE_PROVIDER=s3 with the
//   STORAGE_* values of `.env.example` (STORAGE_PUBLIC_ENDPOINT=http://localhost:3900).
// - The web dev server with PUBLIC_TEST_HARNESS=1, which serves `/dev/upload-harness`.
// - Playwright's `chrome` channel (D28): `npx playwright install chrome`.
//
// playwright.config.ts sets all of this up (E2E_STORAGE=garage by default); with
// E2E_STORAGE=memory the suite is skipped, because the in-memory store's part URLs cannot be
// PUT to from a browser.

const STORAGE = process.env.E2E_STORAGE_ORIGIN ?? 'http://localhost:3900';
const MIB = 1024 * 1024;

test.skip(process.env.E2E_STORAGE !== 'garage', 'needs the API on Garage (see the header of this file)');
test.use({ channel: 'chrome' });
test.describe.configure({ timeout: 180_000 });

interface Seed {
	lead_email: string;
	project_visible: string;
}
let seed: Seed;
let versionId: string;

test.beforeEach(async ({ request, page }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
	await signInAs(page, seed.lead_email);
	// A review version on the first review milestone to upload into.
	const milestones = (await (await page.request.get(`/api/projects/${seed.project_visible}/milestones`)).json()) as {
		id: string;
		kind: string;
	}[];
	const milestone = milestones.find((m) => m.kind === 'review') ?? milestones[0];
	const created = await page.request.post(`/api/projects/${seed.project_visible}/versions`, {
		data: { milestone_id: milestone.id, kind: 'review' }
	});
	expect(created.status()).toBe(201);
	versionId = (await created.json()).id;
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function openHarness(page: Page) {
	await page.goto(`/dev/upload-harness?project=${seed.project_visible}&purpose=review&version=${versionId}`);
	await page.locator('html[data-hydrated]').waitFor();
}

/** A file on disk (so its date stays the same when it is chosen again after a reload). */
function fileOnDisk(info: TestInfo, name: string, size: number, seedByte = 7): string {
	const path = info.outputPath(name);
	mkdirSync(dirname(path), { recursive: true });
	const data = Buffer.alloc(size);
	for (let i = 0; i < size; i += 4096) data[i] = (i / 4096 + seedByte) % 251;
	// An MP4 header, so the name and the bytes agree when the worker sniffs the file.
	data.write('\0\0\0\x18ftypisom', 0, 'latin1');
	writeFileSync(path, data);
	// Files of one name and size in different folders are told apart by their date (the uploader's
	// MEDIA-15 rule). Two files written back to back can share a millisecond on a fast disk, so each
	// seed gets its own date.
	const when = new Date(Date.now() - seedByte * 60_000);
	utimesSync(path, when, when);
	return path;
}

/** The part number of a presigned UploadPart PUT to the store, or null for anything else. */
function partOf(req: Request): number | null {
	if (req.method() !== 'PUT' || !req.url().startsWith(STORAGE)) return null;
	const n = new URL(req.url()).searchParams.get('partNumber');
	return n ? Number(n) : null;
}

function watchParts(page: Page) {
	const sent: number[] = [];
	const ok: number[] = [];
	page.on('request', (req) => {
		const n = partOf(req);
		if (n !== null) sent.push(n);
	});
	page.on('response', (res) => {
		const n = partOf(res.request());
		if (n !== null && res.ok()) ok.push(n);
	});
	return { sent, ok };
}

const row = (page: Page, name = 'hero.mp4') => page.getByTestId('upload-row').filter({ hasText: name });

/**
 * The status of the version's first file. Poll it: a row shows "processing" as soon as its upload
 * completes, while the browser is still putting the file into its item.
 */
async function versionFileStatus(page: Page): Promise<string | undefined> {
	const v = await (await page.request.get(`/api/projects/${seed.project_visible}/versions/${versionId}`)).json();
	return v.items?.[0]?.file?.status;
}

test('uploads_a_40mib_file_in_three_parts', async ({ page }, info) => {
	const parts = watchParts(page);
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
	expect([...parts.ok].sort()).toEqual([1, 2, 3]);
	expect(parts.sent).toHaveLength(3);
	// Attached to the version, and uploaded (the worker is not running in this suite).
	await expect.poll(() => versionFileStatus(page), { timeout: 30_000 }).toMatch(/^(uploaded|processing|ready)$/);
	await expect(page.getByTestId('upload-announcer')).toContainText('hero.mp4');
});

test('retries_a_failed_part', async ({ page }, info) => {
	const parts = watchParts(page);
	let failedOnce = false;
	await page.route(`${STORAGE}/**`, (route) => {
		if (partOf(route.request()) === 2 && !failedOnce) {
			failedOnce = true;
			return route.abort('connectionreset');
		}
		return route.continue();
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
	expect(failedOnce).toBe(true);
	expect([...parts.ok].sort()).toEqual([1, 2, 3]);
	expect(parts.sent.filter((n) => n === 2).length).toBeGreaterThanOrEqual(1);
});

/** Starts an upload, lets part 1 through and holds the rest, then reloads the page. */
async function interruptAfterPartOne(page: Page, path: string) {
	let part1Done!: () => void;
	const part1 = new Promise<void>((r) => (part1Done = r));
	// 'hold' until part 1 is stored, then 'drop' (the held parts and any retry fail, as when the
	// tab closes: unrouting would send the held requests on to storage), then 'pass' after the
	// reload.
	let phase: 'hold' | 'drop' | 'pass' = 'hold';
	const held: Route[] = [];
	await page.route(`${STORAGE}/**`, async (route) => {
		const n = partOf(route.request());
		if (n === null || n === 1 || phase === 'pass') return route.continue();
		if (phase === 'drop') return route.abort('connectionaborted');
		held.push(route);
	});
	const onPart1 = (res: Response) => {
		if (partOf(res.request()) === 1 && res.ok()) part1Done();
	};
	page.on('response', onPart1);
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(path);
	await part1;
	// Give the page a moment to save its resume record, then close the "tab".
	await page.waitForTimeout(500);
	phase = 'drop';
	for (const r of held.splice(0)) await r.abort('connectionaborted').catch(() => {});
	page.off('response', onPart1);
	page.once('dialog', (d) => d.accept());
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	phase = 'pass';
}

test('resumes_after_reload', async ({ page }, info) => {
	const path = fileOnDisk(info, 'hero.mp4', 40 * MIB);
	await interruptAfterPartOne(page, path);
	const unfinished = page.getByTestId('unfinished-row').filter({ hasText: 'hero.mp4' });
	await expect(unfinished).toContainText('Unfinished: hero.mp4 (40 %). Choose the same file to continue');
	const after = watchParts(page);
	await unfinished.getByRole('button', { name: 'Choose file to continue hero.mp4' }).click();
	await page.getByTestId('resume-input').setInputFiles(path);
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
	expect([...after.sent].sort()).toEqual([2, 3]);
	await expect.poll(() => versionFileStatus(page), { timeout: 30_000 }).toMatch(/^(uploaded|processing|ready)$/);
});

test('different_file_cannot_resume', async ({ page }, info) => {
	await interruptAfterPartOne(page, fileOnDisk(info, 'hero.mp4', 40 * MIB));
	// Same name and size, other contents and date.
	const other = fileOnDisk(info, 'other/hero.mp4', 40 * MIB, 99);
	const unfinished = page.getByTestId('unfinished-row').filter({ hasText: 'hero.mp4' });
	await unfinished.getByRole('button', { name: 'Choose file to continue hero.mp4' }).click();
	await page.getByTestId('resume-input').setInputFiles(other);
	await expect(unfinished.getByRole('alert')).toContainText('This is a different file');
	await expect(page.getByTestId('upload-row')).toHaveCount(0);
});

test('cancel_aborts_session', async ({ page }, info) => {
	let partSent!: () => void;
	const sending = new Promise<void>((r) => (partSent = r));
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) === null) return route.continue();
		partSent();
		await new Promise(() => {}); // never finishes
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await expect(row(page)).toHaveAttribute('data-state', 'uploading');
	// The session exists once parts are on their way (before that, cancelling needs no
	// confirmation: nothing has been sent).
	await sending;
	await page.getByRole('button', { name: 'Cancel upload of hero.mp4' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Cancel upload' }).click();
	await expect(page.getByTestId('upload-row')).toHaveCount(0);
	const mine = await (await page.request.get(`/api/me/uploads?project=${seed.project_visible}`)).json();
	expect(mine).toEqual([]);
});

test('offline_pauses_and_recovers', async ({ page, context }, info) => {
	let release!: () => void;
	const released = new Promise<void>((r) => (release = r));
	let partSent!: () => void;
	const sending = new Promise<void>((r) => (partSent = r));
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) !== null) {
			partSent();
			await released;
		}
		await route.continue().catch(() => {});
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await expect(row(page)).toHaveAttribute('data-state', 'uploading');
	// The connection drops while parts are in flight (the upload engine has loaded).
	await sending;
	await context.setOffline(true);
	await expect(row(page)).toHaveAttribute('data-state', 'offline');
	await expect(row(page)).toContainText('Paused: connection lost');
	release();
	await context.setOffline(false);
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
});

test('offline_then_pause_then_online_then_resume_finishes (F-4)', async ({ page, context }, info) => {
	let release!: () => void;
	const released = new Promise<void>((r) => (release = r));
	let partSent!: () => void;
	const sending = new Promise<void>((r) => (partSent = r));
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) !== null) {
			partSent();
			await released;
		}
		await route.continue().catch(() => {});
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await sending;
	await context.setOffline(true);
	await expect(row(page)).toHaveAttribute('data-state', 'offline');
	await page.getByRole('button', { name: 'Pause upload of hero.mp4' }).click();
	await expect(row(page)).toHaveAttribute('data-state', 'paused');
	// The connection comes back while paused: the engine must hear it, or Resume waits forever.
	release();
	await context.setOffline(false);
	await page.getByRole('button', { name: 'Resume upload of hero.mp4' }).click();
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
});

test('in_app_link_while_uploading_asks_before_leaving (F-2)', async ({ page }, info) => {
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) === null) return route.continue();
		await new Promise(() => {}); // never finishes
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	await expect(row(page)).toHaveAttribute('data-state', 'uploading');
	const here = page.url();
	await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Home' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog).toContainText('Leave this page while files are uploading?');
	await dialog.getByRole('button', { name: 'Stay and keep uploading' }).click();
	expect(page.url()).toBe(here);
	await expect(row(page)).toHaveAttribute('data-state', 'uploading');
	// Choosing to leave does leave.
	await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Home' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Leave page' }).click();
	await expect(page).not.toHaveURL(here);
});

test('an_item_is_never_named_after_its_file (S-1, F-1)', async ({ page }, info) => {
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles([
		fileOnDisk(info, 'hero_by_arjun.mp4', 2 * MIB),
		fileOnDisk(info, 'other/hero_by_arjun.mp4', 2 * MIB, 11)
	]);
	await expect(page.getByTestId('upload-row')).toHaveCount(2);
	for (const r of await page.getByTestId('upload-row').all()) {
		await expect(r).toHaveAttribute('data-state', /processing|ready/, { timeout: 120_000 });
	}
	// Two files with the same stem became two items, both neutrally named by the server. A row
	// shows "processing" as soon as its upload completes, while the browser is still putting the
	// file into its item, so wait for the version to hold both.
	const itemNames = async (): Promise<string[]> => {
		const v = await (await page.request.get(`/api/projects/${seed.project_visible}/versions/${versionId}`)).json();
		return v.items.map((i: { slot_name: string }) => i.slot_name);
	};
	await expect.poll(async () => (await itemNames()).length, { timeout: 30_000 }).toBe(2);
	const names = await itemNames();
	expect(names).toHaveLength(2);
	for (const n of names) expect(n).toMatch(/^Item \d+$/);
});

test('uploader_is_keyboard_operable', async ({ page }, info) => {
	let release!: () => void;
	const released = new Promise<void>((r) => (release = r));
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) !== null) await released;
		await route.continue().catch(() => {});
	});
	await openHarness(page);
	const choose = page.getByRole('button', { name: 'Choose files' });
	for (let i = 0; i < 30 && !(await choose.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(choose).toBeFocused();
	const chooser = page.waitForEvent('filechooser');
	await page.keyboard.press('Enter');
	await (await chooser).setFiles(fileOnDisk(info, 'hero.mp4', 40 * MIB));
	// Focus moves to the list heading.
	await expect(page.getByTestId('upload-list-heading')).toBeFocused();
	await page.keyboard.press('Tab');
	const pause = page.getByRole('button', { name: 'Pause upload of hero.mp4' });
	await expect(pause).toBeFocused();
	await page.keyboard.press('Space');
	await expect(row(page)).toHaveAttribute('data-state', 'paused');
	// The same button, renamed, keeps focus.
	await expect(page.getByRole('button', { name: 'Resume upload of hero.mp4' })).toBeFocused();
	release();
	await page.keyboard.press('Enter');
	await expect(row(page)).toHaveAttribute('data-state', 'processing', { timeout: 120_000 });
});

test('uploader_axe_clean', async ({ page }, info) => {
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) === null) return route.continue();
		await new Promise(() => {});
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles([
		fileOnDisk(info, 'hero.mp4', 20 * MIB),
		fileOnDisk(info, 'notes.txt', 10)
	]);
	await expect(row(page, 'notes.txt')).toHaveAttribute('data-state', 'failed');
	await expect(row(page)).toHaveAttribute('data-state', 'uploading');
	const results = await new AxeBuilder({ page }).include('[data-testid="uploader"]').withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(results.violations).toEqual([]);
});

test('uploader_usable_at_375px', async ({ page }, info) => {
	await page.setViewportSize({ width: 375, height: 812 });
	await page.route(`${STORAGE}/**`, async (route) => {
		if (partOf(route.request()) === null) return route.continue();
		await new Promise(() => {});
	});
	await openHarness(page);
	await page.getByTestId('upload-input').setInputFiles(
		fileOnDisk(info, 'a-very-long-file-name-that-an-artist-might-export-v0042-final-final.mp4', 20 * MIB)
	);
	await expect(page.getByTestId('upload-row')).toHaveAttribute('data-state', 'uploading');
	const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
	expect(overflow).toBeLessThanOrEqual(0);
	for (const button of await page.getByTestId('uploader').getByRole('button').all()) {
		const box = await button.boundingBox();
		expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
	}
});
