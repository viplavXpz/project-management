/** Temporary: screenshots of the organizer changes; fails on purpose so they upload. */
import { expect, test, type Page } from '@playwright/test';
import { localOnly, salesFixture, signInAs } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });

async function connect(page: Page, account: string, personId: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({ status: 302, headers: { location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}` } });
	});
	await page.goto(`/sales/people/${personId}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(/google=connected$/);
}

for (const [w, h] of [
	[1366, 768],
	[1093, 615]
]) {
	for (const owner of [true, false]) {
		test(`shots ${w} owner-connected-${owner}`, async ({ page, context, request }) => {
			await localOnly(context);
			expect((await request.post(`${API}/api/test/seed`)).ok()).toBeTruthy();
			const f = await salesFixture(request);
			const p = f.people.find((x) => x.owner_id === f.rep_a.id)!;
			await request.post(`${API}/api/dev/sales/google`, { data: { set_email: { person_id: p.id, email: 'anita@brightleaf.example' } } });
			await page.setViewportSize({ width: w, height: h });
			const who = owner ? f.rep_a : f.lead;
			await signInAs(page, who.email);
			await connect(page, who.email, p.id);
			await context.clearCookies();
			await signInAs(page, f.lead.email);
			await page.goto(`/sales/people/${p.id}`);
			await page.locator('html[data-hydrated]').waitFor();
			const name = `${w}-${owner ? 'on-rep' : 'fallback'}`;
			const shot = (s: string) => page.screenshot({ path: test.info().outputPath(`${name}-${s}.png`) });
			await page.getByRole('button', { name: /^More for/ }).click();
			await page.getByRole('menuitem', { name: 'Book meeting' }).click();
			const dialog = page.getByRole('dialog', { name: 'Book a meeting' });
			await expect(dialog.getByTestId('meeting-guests')).toBeVisible();
			await dialog.getByTestId('meeting-guests').scrollIntoViewIfNeeded();
			await shot('book');
			await dialog.getByTestId('meeting-book').click();
			const done = page.getByRole('dialog', { name: 'Meeting booked' });
			await expect(done.getByTestId('meet-link')).toBeVisible();
			await shot('booked');
			await done.getByRole('button', { name: 'Close' }).click();
			await page.getByTestId('meeting-details').click();
			await shot('line');
			expect(false).toBe(true);
		});
	}
}
