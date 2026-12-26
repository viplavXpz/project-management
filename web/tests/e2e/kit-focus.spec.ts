/**
 * Keyboard focus in the shared kit (round 5, area 7):
 * - 7.2: in a Windows contrast theme (forced colours) a chosen control says "selected" with a
 *   ring of the theme's highlight inside it; that ring must not replace the focus ring when the
 *   chosen control has the focus.
 * - 7.3: Dismiss and Undo take their toast away, and the focus goes back to where it was before
 *   it came into the toast (or to the page's main content when that is gone), never to the body.
 *
 * Starts from the test seed and the small schedule fixture: the Schedule's "Rows" switch has a
 * pressed and an unpressed button. A toast is shown through the app's own module, as in
 * floating.spec.ts.
 */
import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let lead = '';

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	lead = ((await res.json()) as { lead_email: string }).lead_email;
	const small = await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	expect(small.ok(), await small.text()).toBeTruthy();
});

async function openSchedule(page: Page) {
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: lead } })).status()).toBe(204);
	await page.goto('/schedule?view=person&zoom=month');
	await page.locator('html[data-hydrated]').waitFor();
}

const outline = (l: Locator) =>
	l.evaluate((el) => {
		const s = getComputedStyle(el);
		return { style: s.outlineStyle, width: s.outlineWidth, color: s.outlineColor, offset: s.outlineOffset, focus: el.matches(':focus-visible') };
	});

test('in a contrast theme a pressed control that has the focus shows the focus ring, not only the selected ring', async ({ page }) => {
	await page.emulateMedia({ forcedColors: 'active' });
	await openSchedule(page);
	const pressed = page.getByTestId('mode-person');
	const other = page.getByTestId('mode-project');
	await expect(pressed).toHaveAttribute('aria-pressed', 'true');
	await expect(other).toHaveAttribute('aria-pressed', 'false');
	// Unfocused, the pressed one wears the selected ring inside it.
	const resting = await outline(pressed);
	expect(resting.style).toBe('solid');
	expect(resting.offset).toBe('-4px');
	// Focused from the keyboard (Shift+Tab back onto it from the next button), it wears the focus
	// ring outside it instead: a different ring from the resting one.
	await other.focus();
	await page.keyboard.press('Shift+Tab');
	await expect(pressed).toBeFocused();
	const focused = await outline(pressed);
	expect(focused.focus).toBe(true);
	expect(focused.style).toBe('solid');
	expect(focused.offset).toBe('2px');
	expect(`${focused.offset} ${focused.color}`).not.toBe(`${resting.offset} ${resting.color}`);
	// An unpressed button keeps its ordinary focus ring.
	await page.keyboard.press('Tab');
	await expect(other).toBeFocused();
	const plain = await outline(other);
	expect(plain.style).toBe('solid');
	expect(plain.offset).toBe('2px');
	await page.screenshot({ path: 'test-results/shots/kit-focus-forced-colours.png' });
});

/** The address the page loaded one of the app's own modules from (as floating.spec.ts). */
async function moduleUrl(page: Page, path: string): Promise<string> {
	return page.evaluate((p) => {
		const loaded = performance.getEntriesByType('resource').map((e) => e.name).filter((n) => new URL(n).pathname === p);
		return loaded.at(-1) ?? p;
	}, path);
}

async function showToast(page: Page, text: string, how: 'sticky' | 'undo') {
	const url = await moduleUrl(page, '/src/lib/ui/toast.svelte.ts');
	await page.evaluate(
		async ([u, t, h]) => {
			const m = (await import(/* @vite-ignore */ u)) as { toast: (text: string, o: object) => void };
			const w = window as unknown as { undone?: number };
			m.toast(t, h === 'sticky' ? { tone: 'warning', ms: 0 } : { ms: 0, undo: () => (w.undone = (w.undone ?? 0) + 1) });
		},
		[url, text, how]
	);
	const toast = page.getByTestId('toast').filter({ hasText: text });
	await expect(toast).toBeVisible();
	return toast;
}

test('dismiss and undo on a toast give the focus back to where it was, or to the main content', async ({ page }) => {
	await openSchedule(page);
	const from = page.getByTestId('mode-project');

	// Dismiss, from the keyboard.
	let toast = await showToast(page, 'A kept warning', 'sticky');
	await from.focus();
	await toast.getByRole('button', { name: 'Dismiss' }).focus();
	await page.keyboard.press('Enter');
	await expect(toast).toHaveCount(0);
	await expect(from).toBeFocused();

	// Undo.
	toast = await showToast(page, 'Moved it', 'undo');
	await from.focus();
	await toast.getByRole('button', { name: 'Undo' }).focus();
	await page.keyboard.press('Enter');
	await expect(toast).toHaveCount(0);
	expect(await page.evaluate(() => (window as unknown as { undone?: number }).undone)).toBe(1);
	await expect(from).toBeFocused();

	// The place it came from is gone meanwhile: the main content takes the focus, not the body.
	toast = await showToast(page, 'Another kept warning', 'sticky');
	await from.focus();
	await toast.getByRole('button', { name: 'Dismiss' }).focus();
	await from.evaluate((el) => el.remove());
	await page.keyboard.press('Enter');
	await expect(toast).toHaveCount(0);
	await expect(page.locator('main#main')).toBeFocused();
	expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});
