/**
 * The ten walk-throughs (AI helper, Task 1.2): each one is started from the Help page's "Show me"
 * by a person who holds the right it needs, then stepped to its end, at a desktop and a phone
 * width. Every step's target must be on screen and inside the clear window the overlay cuts.
 * One walk-through points into an open dialog (Share): its note must stay reachable there.
 */
import { expect, test, type Page } from '@playwright/test';
import { GUIDES } from '../../src/lib/guides/catalogue';
import type { GuideDef } from '../../src/lib/guides/types';
import { API, WEB } from './stack';
import { reviewFixture, seed as seedTest, signInAs, type ReviewFixture } from './review-helpers';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 180_000 });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;
let fixture: ReviewFixture;

test.beforeEach(async ({ request }) => {
	seed = await seedTest(request);
	// A shared image version with the client's comments sent: the artist who made it has fixes.
	fixture = await reviewFixture(request, { state: 'sent', kind: 'image', uploaded_by_artist: true });
});

/** A ready draft on the seed project's "Layout review" (so a draft row and a Share button exist). */
async function makeDraft(page: Page) {
	const base = `/api/projects/${seed.project_visible}`;
	const list = (await (await page.request.get(`${base}/milestones`)).json()) as { id: string; name: string }[];
	const milestone = list.find((m) => m.name === 'Layout review');
	expect(milestone, 'the seed has a Layout review milestone').toBeTruthy();
	const made = await page.request.post(`${base}/versions`, { data: { milestone_id: milestone!.id, kind: 'review' } });
	expect(made.status()).toBe(201);
	const v = (await made.json()) as { id: string };
	const item = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, version_id: v.id, fixture: 'image', slot_name: 'Hero' }
	});
	expect(item.ok(), 'media fixture').toBeTruthy();
}

const byId = (id: string): GuideDef => GUIDES.find((g) => g.id === id)!;

/** Who walks each one, and the project it is shown on. */
function who(id: string): { email: string; project: string } {
	return id === 'upload-fix' || id === 'mark-fix-done'
		? { email: fixture.artists[0].email, project: fixture.project_id }
		: { email: seed.lead_email, project: seed.project_visible };
}

const note = (page: Page, g: GuideDef) => page.getByRole('dialog', { name: g.title, exact: true });

/** The window the overlay cuts round the step's target, and the target itself (both in screen pixels). */
async function boxes(page: Page, target: string) {
	return page.evaluate((t) => {
		const hole = document.querySelector('#guide-hole rect[fill="black"]');
		const el = document.querySelector(`[data-guide="${t}"]`);
		if (!hole || !el) return null;
		const h = { x: +hole.getAttribute('x')!, y: +hole.getAttribute('y')!, w: +hole.getAttribute('width')!, h: +hole.getAttribute('height')! };
		const r = el.getBoundingClientRect();
		const vw = document.documentElement.clientWidth;
		const vh = document.documentElement.clientHeight;
		// The part of the target on screen (a tall section is cut by the screen, not by the hole).
		const left = Math.max(r.left, 0);
		const top = Math.max(r.top, 0);
		const right = Math.min(r.right, vw);
		const bottom = Math.min(r.bottom, vh);
		return { hole: h, on: { left, top, right, bottom }, visible: right > left && bottom > top };
	}, target);
}

async function walk(page: Page, g: GuideDef) {
	const card = note(page, g);
	for (const [i, step] of g.steps.entries()) {
		await expect(card).toContainText(`${i + 1} of ${g.steps.length}`);
		await expect(card).toContainText(step.text.slice(0, 40));
		const target = page.locator(`[data-guide="${step.target}"]`).first();
		await expect(target, `step ${i + 1}: ${step.target} is on screen`).toBeVisible();
		await expect(card).not.toContainText("This isn't on your screen");
		// The target sits inside the clear window (the page may still be scrolling it into view).
		await expect
			.poll(
				async () => {
					const b = await boxes(page, step.target);
					if (!b || !b.visible) return false;
					const { hole, on } = b;
					const t = 2;
					return on.left >= hole.x - t && on.top >= hole.y - t && on.right <= hole.x + hole.w + t && on.bottom <= hole.y + hole.h + t;
				},
				{ message: `step ${i + 1}: ${step.target} is inside the hole`, timeout: 8000 }
			)
			.toBe(true);

		// The note does not sit on the target (a fixed bar at the bottom of a phone is the risk).
		await expect
			.poll(
				() =>
					page.evaluate((t) => {
						const el = document.querySelector(`[data-guide="${t}"]`)!.getBoundingClientRect();
						const n = document.querySelector('.guide .note')!.getBoundingClientRect();
						const w = Math.min(el.right, n.right) - Math.max(el.left, n.left);
						const h = Math.min(el.bottom, n.bottom) - Math.max(el.top, n.top);
						return w > 0 && h > 0 ? w * h : 0;
					}, step.target),
				{ message: `step ${i + 1}: the note covers ${step.target}`, timeout: 5000 }
			)
			.toBeLessThan(4);

		const last = i === g.steps.length - 1;
		if (step.waitFor === 'click') {
			await target.click();
		} else if (step.waitFor === 'navigation') {
			await target.locator('a').first().click();
		} else {
			await card.getByRole('button', { name: last ? 'Done' : 'Next', exact: true }).click();
		}
		if (last && step.waitFor) {
			// A last step that waited for the person's own press: the note is still there to close.
			await card.getByRole('button', { name: 'Done', exact: true }).click();
		}
	}
	await expect(card).toHaveCount(0);
}

async function startFromHelp(page: Page, g: GuideDef) {
	const { email, project } = who(g.id);
	await signInAs(page, email);
	// Only what the walk-through needs on screen: a draft to open, or an answer the client owes.
	if (g.id === 'add-files' || g.id === 'share-version') await makeDraft(page);
	if (g.id === 'record-decision') {
		const res = await page.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: project, state: 'sent' } });
		expect(res.ok(), 'decisions fixture').toBeTruthy();
	}
	await page.goto(`/help?project=${project}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: `Show me: ${g.title}`, exact: true }).click();
	await expect(note(page, g)).toBeVisible();
}

for (const [label, size] of [
	['desktop', { width: 1440, height: 900 }],
	['phone', { width: 390, height: 844 }]
] as const) {
	test.describe(label, () => {
		test.use({ viewport: size });

		for (const g of GUIDES) {
			test(`${g.id.replace(/-/g, '_')}_walks_to_its_end`, async ({ page }) => {
				await startFromHelp(page, g);
				await walk(page, g);
			});
		}
	});
}

for (const [label, size] of [
	['desktop', { width: 1440, height: 900 }],
	['phone', { width: 390, height: 844 }]
] as const) {
	test.describe(`over an open dialog, ${label}`, () => {
		test.use({ viewport: size });
		test(`the_share_walk_through_note_stays_clickable_and_focusable_over_the_open_dialog_${label}`, async ({ page }) => {
			const g = byId('share-version');
			await startFromHelp(page, g);
			const card = note(page, g);
			// Step 1 waits for the page change, step 2 for the person's own press of Share with client.
			await page.locator('[data-guide="draft-row"] a').first().click();
			await expect(card).toContainText('2 of 3');
			await page.locator('[data-guide="share"]').click();
			await expect(card).toContainText('3 of 3');
			const dialog = page.getByRole('dialog', { name: 'Share with client', exact: true });
			await expect(dialog).toBeVisible();
			await expect(dialog.locator('[data-guide="share-confirm"]')).toBeVisible();
			// The note is above the open dialog and its buttons take focus and presses.
			const done = card.getByRole('button', { name: 'Done', exact: true });
			await done.focus();
			await expect(done).toBeFocused();
			const back = card.getByRole('button', { name: 'Back', exact: true });
			await back.click();
			await expect(card).toContainText('2 of 3');
			await card.getByRole('button', { name: 'Next', exact: true }).click();
			await expect(card).toContainText('3 of 3');
			await done.click();
			await expect(card).toHaveCount(0);
			// The dialog is still open and works again: its focus trap is back.
			await expect(dialog).toBeVisible();
			await dialog.getByRole('button', { name: 'Cancel' }).click();
			await expect(dialog).toHaveCount(0);
		});
	});
}

test('a_person_without_the_right_sees_the_missing_note', async ({ page }) => {
	const g = byId('send-plan');
	await signInAs(page, seed.artist_email);
	// The Help page does not offer it to an artist.
	await page.goto(`/help?project=${seed.project_visible}`);
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('guide-list').first()).toBeVisible();
	await expect(page.getByRole('button', { name: `Show me: ${g.title}`, exact: true })).toHaveCount(0);
	// Started anyway (the helper may name it), the note says so instead of pointing at nothing.
	await page.goto(`/projects/${seed.project_visible}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.evaluate(async () => {
		const path = '/src/lib/guides/run.svelte.ts';
		const { guides } = await import(/* @vite-ignore */ path);
		guides.start('send-plan');
	});
	const card = note(page, g);
	await expect(card).toContainText("This isn't on your screen. You may not have access to it.", { timeout: 6000 });
	await card.getByRole('button', { name: 'Done', exact: true }).click();
	await expect(card).toHaveCount(0);
});

test('help_lists_the_walk_throughs_the_rights_allow_and_the_menu_leads_there', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	await page.goto(`/projects/${seed.project_visible}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('account').click();
	await page.getByRole('menuitem', { name: 'Help' }).click();
	await expect(page).toHaveURL(/\/help\?project=/);
	const list = page.getByTestId('guide-list');
	await expect(list.getByRole('button', { name: /^Show me: / })).not.toHaveCount(0);
	await expect(list.getByRole('button', { name: 'Show me: Mark a fix done', exact: true })).toBeVisible();
	await expect(list.getByRole('button', { name: "Show me: Find a project's final files", exact: true })).toBeVisible();
	await expect(list.getByRole('button', { name: 'Show me: Send the plan', exact: true })).toHaveCount(0);
	await expect(list.getByRole('button', { name: 'Show me: Share a version with the client', exact: true })).toHaveCount(0);
});

test('a_client_is_offered_help_and_no_walk_throughs', async ({ page }) => {
	await signInAs(page, seed.client_email);
	await page.goto('/');
	await page.locator('html[data-hydrated]').waitFor();
	// Help is in the client's top bar and account menu (ruling 14).
	await expect(page.getByTestId('top-help')).toBeVisible();
	await page.getByTestId('account').click();
	await expect(page.getByRole('menuitem', { name: 'Help' })).toHaveCount(1);
	await page.keyboard.press('Escape');
	// The page itself: short answers and a way to write to the studio, never the walk-throughs.
	await page.getByTestId('top-help').click();
	await page.waitForURL((u) => u.pathname === '/help');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByTestId('client-help')).toBeVisible();
	await expect(page.getByTestId('write-to-studio')).toBeVisible();
	await expect(page.getByTestId('guide-list')).toHaveCount(0);
	await expect(page.getByRole('heading', { name: 'Walk-throughs' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: /^Show me: / })).toHaveCount(0);
});
