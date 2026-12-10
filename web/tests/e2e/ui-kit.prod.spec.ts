import { expect, test } from '@playwright/test';
import { PROD_API } from './stack';

// The UI kit's floating widgets (Bits UI positions them with inline styles) under the production
// build's Content-Security-Policy: no violation, no console error. Runs only with
// playwright.prod.config.ts (which serves /dev/ui-kit via PUBLIC_TEST_HARNESS=1).

test('prod_build_ui_kit_widgets_have_no_csp_violations', async ({ page }) => {
	const seed = (await (await page.request.post(`${PROD_API}/api/test/seed`)).json()) as { admin_email: string };
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).ok()).toBeTruthy();
	await page.addInitScript(() => {
		const w = window as unknown as { __csp: string[] };
		w.__csp = [];
		document.addEventListener('securitypolicyviolation', (e) => w.__csp.push(`${e.effectiveDirective} ${e.blockedURI}`));
	});
	const consoleErrors: string[] = [];
	page.on('console', (m) => {
		if (m.type() === 'error') consoleErrors.push(m.text());
	});
	await page.goto('/dev/ui-kit');
	await page.locator('html[data-hydrated]').waitFor();

	// Dialog with a nested Select.
	await page.getByTestId('open-dialog').click();
	const dialog = page.getByRole('dialog', { name: 'Assign the review' });
	await dialog.getByRole('combobox', { name: 'Role' }).click();
	await page.getByRole('option', { name: 'Artist', exact: true }).click();
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	// Menu, popover off a point, tooltip, date picker.
	await page.getByRole('button', { name: 'Actions for Final 2' }).click();
	await expect(page.getByRole('menu')).toBeVisible();
	await page.keyboard.press('Escape');
	await page.getByTestId('pin-stage').click({ position: { x: 40, y: 20 } });
	await expect(page.getByRole('dialog', { name: 'Comment at this point' })).toBeVisible();
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Copy the link' }).hover();
	await expect(page.getByRole('tooltip')).toBeVisible();
	await page.getByRole('button', { name: /^Due date/ }).click();
	await expect(page.getByRole('dialog', { name: 'Due date' })).toBeVisible();
	await page.getByRole('dialog', { name: 'Due date' }).getByRole('button', { name: 'Today' }).click();
	await expect(page.getByTestId('date-value')).toHaveText(/^\d{4}-\d{2}-\d{2}$/);

	expect(await page.evaluate(() => (window as unknown as { __csp: string[] }).__csp)).toEqual([]);
	expect(consoleErrors).toEqual([]);
});
