/**
 * Sales CRM lane A: the wrap-up card. Written by lane A; run in Wave 2.
 * "Call from my phone" opens the card; No answer saves NR and attempt 1; a connected call saves
 * CB tomorrow with a remark; the pill blocks a second call until the first is saved.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

let f: SalesFixture;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
});

async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

const mineAt = (n: number) => f.people.filter((p) => p.owner_id === f.rep_a.id)[n];

/** The phone dialler is not there in a test browser: stop the `tel:` navigation. */
async function noDialler(page: Page) {
	await page.route('tel:*', (r) => r.abort());
	await page.addInitScript(() => {
		document.addEventListener('click', (e) => {
			const a = (e.target as HTMLElement).closest('a[href^="tel:"]');
			if (a) e.preventDefault();
		});
	});
}

async function callFromPhone(page: Page) {
	await page.getByTestId('phone-menu').first().click();
	await page.getByRole('menuitem', { name: 'Call from my phone' }).click();
	await expect(page.getByTestId('wrapup-card')).toBeVisible();
}

/** "Save and next" moves on to the next person on the rep's list (design §7.1): come back to
 *  the person the call was with. */
async function saveAndBack(page: Page, personId: string) {
	await page.getByTestId('wrapup-card').getByTestId('wrapup-save').click();
	await expect(page.getByTestId('wrapup-card')).toHaveCount(0);
	await page.goto(`/sales/people/${personId}`);
	await hydrated(page);
}

test('no answer: the person shows NR and attempt 1', async ({ page }) => {
	const p = mineAt(0);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-no-answer').click();
	await saveAndBack(page, p.id);
	await expect(page.getByTestId('timeline').getByText('NR. No answer, attempt 1.')).toBeVisible();
	await expect(page.getByText('NR', { exact: false }).first()).toBeVisible();
});

test('connected: CB tomorrow with a remark lands on the timeline', async ({ page }) => {
	const p = mineAt(1);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const card = page.getByTestId('wrapup-card');
	await card.getByTestId('status-CB').click();
	await card.getByTestId('chip-Tomorrow').click();
	await card.getByTestId('wrapup-remark').fill('Liked the mixer film.');
	await saveAndBack(page, p.id);
	await expect(page.getByTestId('timeline').getByText('CB. Liked the mixer film.')).toBeVisible();
});

test('connected: Later today saves a call-back with a time and moves on', async ({ page }) => {
	const p = mineAt(2);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const card = page.getByTestId('wrapup-card');
	await card.getByTestId('wrapup-remark').fill('In a meeting, call later.');
	// One click: no status to pick, the server sets CB a few hours on.
	await card.getByTestId('later-today').click();
	await expect(page.getByTestId('wrapup-card')).toHaveCount(0);
	await expect(page.getByText(/^Back on your list /).first()).toBeVisible();
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('timeline').getByText('CB. In a meeting, call later.')).toBeVisible();
	await expect(page.getByText(/CB · follow up /)).toBeVisible();
});

test('Escape shrinks the card to the pill, and the pill blocks a call to someone else', async ({ page }) => {
	const first = mineAt(0);
	const second = mineAt(2);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${first.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('wrapup-card')).toBeHidden();
	await expect(page.getByTestId('wrapup-pill')).toHaveText('1 call to wrap up');
	// Another person's call cannot start until this one is saved. The rep moves on in the app (a
	// colleague at the same company); the card stays a pill.
	await page.getByRole('tab', { name: /^Company/ }).click();
	await page.getByRole('link', { name: second.name, exact: true }).click();
	await expect(page.getByRole('heading', { name: second.name, level: 1 })).toBeVisible();
	await expect(page.getByTestId('wrapup-pill')).toBeVisible();
	await page.getByTestId('phone-menu').first().click();
	await expect(page.getByRole('menuitem', { name: /Wrap up the last call first/ })).toBeVisible();
	await page.keyboard.press('Escape');
	// The pill opens the card again.
	await page.getByTestId('wrapup-pill').click();
	await expect(page.getByTestId('wrapup-card')).toBeVisible();
});

test('Escape in the date picker closes the picker only; the card keeps what was chosen', async ({ page }) => {
	const p = mineAt(4);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const card = page.getByTestId('wrapup-card');
	await card.getByTestId('status-CB').click();
	await card.getByTestId('wrapup-remark').fill('Call after the trade fair.');
	await card.getByRole('button', { name: /^Follow-up day/ }).click();
	await expect(page.locator('.ui-cal')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.locator('.ui-cal')).toHaveCount(0);
	await expect(card).toBeVisible();
	await expect(card.getByTestId('wrapup-remark')).toHaveValue('Call after the trade fair.');
	await expect(card.getByTestId('status-CB')).toHaveAttribute('aria-pressed', 'true');
	// Shrinking and opening again keeps them too.
	await card.getByTestId('wrapup-remark').focus();
	await page.keyboard.press('Escape');
	await expect(card).toBeHidden();
	await page.getByTestId('wrapup-pill').click();
	await expect(card.getByTestId('wrapup-remark')).toHaveValue('Call after the trade fair.');
	await expect(card.getByTestId('status-CB')).toHaveAttribute('aria-pressed', 'true');
});

test('a call from my phone survives a reload until it is saved', async ({ page }) => {
	const p = mineAt(1);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('wrapup-card')).toBeVisible();
	await page.getByTestId('toggle-no-answer').click();
	await page.getByTestId('wrapup-save').click();
	await expect(page.getByTestId('wrapup-card')).toHaveCount(0);
	// Saved: a reload brings nothing back.
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('wrapup-card')).toHaveCount(0);
	await expect(page.getByTestId('wrapup-pill')).toHaveCount(0);
});

test('a call back from the no answer form sets CB', async ({ page }) => {
	const p = mineAt(3);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-no-answer').click();
	await page.getByTestId('call-back-on').click();
	await page.getByTestId('callback').getByRole('button', { name: 'Tomorrow' }).click();
	await saveAndBack(page, p.id);
	await expect(page.getByTestId('timeline').getByText(/^CB\. No answer, attempt 1\./)).toBeVisible();
});

test('the card has no accessibility violations at desktop and phone width', async ({ page }) => {
	const p = mineAt(0);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	for (const width of [1280, 390]) {
		await page.setViewportSize({ width, height: 900 });
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await callFromPhone(page);
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => v.id), `${width}px`).toEqual([]);
		await page.keyboard.press('Escape');
		await page.reload();
	}
});
