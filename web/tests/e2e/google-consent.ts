/**
 * Google's consent page, answered without ever reaching Google (as `sales-email-meetings.spec.ts`
 * does): the click's request to our own `/api/sales/google/connect` is sent here without following
 * its redirect (the state cookie it sets lands in this browser), and the browser goes straight to
 * our callback with a code (the consenting account's address) and the state Google would echo.
 * Needs the API's `SALES_GOOGLE_FAKE=1` (playwright.config.ts).
 */
import type { Page } from '@playwright/test';
import { WEB } from './stack';

export async function fakeConsent(page: Page, account: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({
			status: 302,
			headers: {
				location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(account)}&state=${encodeURIComponent(state)}`
			}
		});
	});
}
