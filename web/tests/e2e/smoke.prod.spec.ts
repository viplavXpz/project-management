import { expect, test } from '@playwright/test';

// Runs only with playwright.prod.config.ts (the production build behind its real CSP).

test('the sign-in page hydrates under the production Content-Security-Policy', async ({ page }) => {
	const violations: string[] = [];
	page.on('console', (msg) => {
		if (msg.type() === 'error' && /Content Security Policy|Refused to/i.test(msg.text())) {
			violations.push(msg.text());
		}
	});
	const res = await page.goto('/sign-in');
	expect(res?.status()).toBe(200);
	const csp = res?.headers()['content-security-policy'] ?? '';
	expect(csp, 'the production build sends a CSP').toContain("default-src 'self'");
	// The inline bootstrap ran (it is allowed only by its hash): the app is interactive.
	await page.locator('html[data-hydrated]').waitFor();
	// "Email", or "Email or WhatsApp number" where codes also go by WhatsApp.
	await expect(page.getByLabel(/^Email/)).toBeVisible();
	expect(violations).toEqual([]);
});

test('signed-out visitors to the app are sent to sign-in', async ({ page }) => {
	await page.goto('/');
	await expect(page).toHaveURL(/\/sign-in/);
});
