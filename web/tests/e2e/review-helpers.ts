/**
 * Shared set-up for the Plan 4 review specs: the test seed, the review fixture
 * (`POST /api/test/review-fixture`) and signing in as one of its people.
 */
import { expect, type APIRequestContext, type Page } from '@playwright/test';
import { API } from './stack';

export interface Person {
	user_id: string;
	email: string;
}

export interface ReviewFixture {
	project_id: string;
	milestone_id: string;
	version_id: string;
	client_number: number;
	items: { item_id: string; slot_id: string; file_id: string }[];
	lead: Person;
	artists: Person[];
	client_lead: Person | null;
	reviewer: Person | null;
	drafts?: string[];
	held_back?: string;
	logged?: string[];
	comment_ids?: string[];
	next_version_id?: string;
}

export async function seed(request: APIRequestContext) {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	return res.json();
}

export async function reviewFixture(request: APIRequestContext, body: Record<string, unknown>): Promise<ReviewFixture> {
	const res = await request.post(`${API}/api/test/review-fixture`, { data: body });
	expect(res.ok(), `review fixture ${JSON.stringify(body)}: ${await res.text()}`).toBeTruthy();
	return res.json();
}

export async function signInAs(page: Page, email: string) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
}

/** Open the review page of the fixture's version and wait for the page's JavaScript. */
export async function openReview(page: Page, f: ReviewFixture, query = '') {
	await page.goto(`/projects/${f.project_id}/versions/${f.version_id}${query}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('media-stage')).toBeVisible();
}

/** The picture takes a comment at once, without any button first: wait until it does. */
export async function markOn(page: Page) {
	await expect(page.getByTestId('annotation-layer')).toHaveAttribute('data-mode', 'point');
}

/** The room's "..." and one of its entries. */
export async function roomMenu(page: Page, item: string | RegExp) {
	await page.getByTestId('room-menu').click();
	await page.getByRole('menuitem', { name: item }).click();
}

/** The dialog that sends comments. */
export const sendDialog = (page: Page) => page.getByRole('dialog', { name: /^Send .* to the studio\?$/ });

/** Skip when the API runs on the in-memory store (no real signed URLs for the player). */
export async function needsRealStorage(page: Page, f: ReviewFixture, skip: (cond: boolean, why: string) => void) {
	const m = await (await page.request.get(`/api/projects/${f.project_id}/files/${f.items[0].file_id}/media`)).json();
	skip(!/^https?:/.test(m.sources?.[0]?.url ?? ''), 'needs the Garage object store (STORAGE_PROVIDER=s3), not memory://');
}

/** Expected mean red of luma-coded frame N (the Plan 3 fixture: luma 16 + (N × 37) mod 220). */
export function expectedGrey(n: number): number {
	return Math.min(255, (((n * 37) % 220) * 255) / 219);
}

/** The mean red value of what is shown: the exact-frame canvas when it is up, else the video. */
export async function shownGrey(page: Page): Promise<number> {
	return page.evaluate(() => {
		const canvas = document.querySelector<HTMLCanvasElement>('[data-testid="exact-frame"]');
		const v = document.querySelector('video')!;
		const exact = canvas && getComputedStyle(canvas).visibility === 'visible' && canvas.width > 0;
		const src: CanvasImageSource = exact ? canvas! : v;
		const w = exact ? canvas!.width : v.videoWidth;
		const h = exact ? canvas!.height : v.videoHeight;
		if (!exact && (v.seeking || v.readyState < 2)) return -1;
		const c = document.createElement('canvas');
		c.width = w;
		c.height = h;
		const g = c.getContext('2d', { willReadFrequently: true })!;
		g.drawImage(src, 0, 0);
		const d = g.getImageData(0, 0, w, h).data;
		let sum = 0;
		for (let i = 0; i < d.length; i += 4) sum += d[i];
		return sum / (d.length / 4);
	});
}

export async function expectGrey(page: Page, n: number) {
	await expect.poll(async () => Math.abs((await shownGrey(page)) - expectedGrey(n)), { timeout: 10_000 }).toBeLessThanOrEqual(6);
}

/**
 * The next 12:00 Asia/Kolkata (06:30 UTC) at or after the real clock. The notification engine
 * holds messages during the recipient's quiet hours (9 pm to 9 am), so a spec that drains at
 * the real time would send nothing when it runs at night; it drains at this instant instead.
 */
export function wakingHours(): string {
	const now = new Date();
	const noon = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate(), 6, 30));
	if (noon.getTime() < now.getTime()) noon.setUTCDate(noon.getUTCDate() + 1);
	return noon.toISOString();
}
