import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// This worker's own web server (see stack.ts and playwright.config.ts).
test.use({ baseURL: WEB });

// The focus ring is white, never the main button's orange (redesign, system.md H5).
const FOCUS = 'rgb(255, 255, 255)';

let seed: {
	admin_email: string;
	client_email: string;
	project_visible: string;
	project_hidden: string;
};

// A clean studio (and clean sign-in rate limits) for every test.
test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

/** The newest code emailed to `to`, or null. */
async function latestCode(request: APIRequestContext, to: string): Promise<string | null> {
	const res = await request.get(`${API}/api/test/last-email`, { params: { to } });
	if (!res.ok()) return null;
	const { text } = await res.json();
	return /(\d{6})/.exec(text)?.[1] ?? null;
}

/** Open a page and wait until its JavaScript is running (clicks before that do nothing). */
async function open(page: Page, url: string) {
	await page.goto(url);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Ask for a code and return the NEW one (sending is deferred, so poll until it changes). */
async function requestCode(page: Page, request: APIRequestContext, identifier: string) {
	const before = await latestCode(request, identifier);
	await page.getByLabel('Email or WhatsApp number').fill(identifier);
	await page.getByRole('button', { name: 'Send me a code' }).click();
	await expect(page).toHaveURL(/\/sign-in\/code/);
	for (let i = 0; i < 40; i++) {
		const now = await latestCode(request, identifier);
			if (now && now !== before) return now;
		await new Promise((r) => setTimeout(r, 250));
	}
	return before ?? '';
}

/** Full code sign-in; ends on whatever page the app sends the person to. */
async function signIn(page: Page, request: APIRequestContext, email: string) {
	const code = await requestCode(page, request, email);
	await page.getByLabel('6-digit code').fill(code);
}

test.describe('on a 375px phone', () => {
	test.use({ viewport: { width: 375, height: 812 } });

	test('client signs in on a phone and lands on return_to @ci', async ({ page, request }) => {
		await open(page, `/projects/${seed.project_visible}`);
		await expect(page).toHaveURL(/\/sign-in\?return_to=/);
		await signIn(page, request, seed.client_email);
		await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}$`));
		await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
		const fits = await page.evaluate(
			() => document.documentElement.scrollWidth <= window.innerWidth
		);
		expect(fits, 'no horizontal scrolling at 375px').toBe(true);
	});

	test('an unknown identifier looks exactly like a known one @ci', async ({ page, playwright }) => {
		/** What the API answers, and what the next page says, for one address. */
		async function attempt(identifier: string) {
			const ctx = await playwright.request.newContext({ baseURL: WEB });
			const res = await ctx.post('/api/auth/code/request', { data: { identifier } });
			const body = await res.json().catch(() => null);
			await ctx.dispose();

			await open(page, '/sign-in');
			await page.getByLabel('Email or WhatsApp number').fill(identifier);
			await page.getByRole('button', { name: 'Send me a code' }).click();
			await expect(page).toHaveURL(/\/sign-in\/code\?challenge=[0-9a-f-]{36}/);
			await expect(page.getByLabel('6-digit code')).toBeVisible();
			// Everything on the page but the address itself (and the resend countdown) must match.
			const text = (await page.locator('main').innerText())
				.replaceAll(identifier, '<address>')
				.replace(/\d+s\b/g, 'Ns');
			return {
				status: res.status(),
				keys: body ? Object.keys(body).sort() : null,
				challengeShape: typeof body?.challenge_id === 'string' && /^[0-9a-f-]{36}$/.test(body.challenge_id),
				text
			};
		}
		const known = await attempt(seed.client_email);
		const unknown = await attempt('nobody@example.com');
		expect(unknown.status).toBe(known.status);
		expect(unknown.keys).toEqual(known.keys);
		expect(unknown.challengeShape).toBe(true);
		expect(known.challengeShape).toBe(true);
		expect(unknown.text).toBe(known.text);
	});

	test('a pasted code with a space keeps all six digits', async ({ page }) => {
		await open(page, '/sign-in');
		await page.getByLabel('Email or WhatsApp number').fill('nobody@example.com');
		await page.getByRole('button', { name: 'Send me a code' }).click();
		await expect(page).toHaveURL(/\/sign-in\/code/);
		await page.locator('html[data-hydrated]').waitFor();
		const input = page.getByLabel('6-digit code');
		await input.focus();
		const [verify] = await Promise.all([
			page.waitForRequest((r) => r.url().endsWith('/api/auth/code/verify')),
			page.keyboard.insertText('123 456')
		]);
		expect(verify.postDataJSON().code).toBe('123456');
	});
});

test('a project the client is not on is the plain not-found page', async ({ page, request }) => {
	await open(page, '/sign-in');
	await signIn(page, request, seed.client_email);
	// One project: it opens directly (redesign, spec 4).
	await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}$`));
	await page.goto(`/projects/${seed.project_hidden}`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('studio button starts the Google flow @ci', async ({ page }) => {
	await page.route('**/api/auth/google/start**', (route) =>
		route.fulfill({ status: 200, contentType: 'text/plain', body: 'google' })
	);
	await open(page, '/sign-in?return_to=/projects/abc');
	// The client tab is open first; the Google button is on the team tab.
	await page.getByRole('tab', { name: 'I work at Xperienz' }).click();
	// The browser itself goes there (a page load of the main frame), never the app's router asking
	// for that address's data (`…/__data.json`), which would answer Not found.
	const data: string[] = [];
	page.on('request', (r) => {
		if (r.url().includes('__data.json')) data.push(r.url());
	});
	const [req] = await Promise.all([
		page.waitForRequest((r) => new URL(r.url()).pathname === '/api/auth/google/start' && r.isNavigationRequest() && r.frame() === page.mainFrame()),
		page.getByRole('link', { name: 'Sign in with Google' }).click()
	]);
	expect(new URL(req.url()).searchParams.get('return_to')).toBe('/projects/abc');
	await expect(page.getByText('google', { exact: true })).toBeVisible();
	expect(data.filter((u) => u.includes('/api/')), 'no data request for an /api address').toEqual([]);
});

test('an address no page answers is Not found, to a POST as much as to a GET @ci', async ({ request }) => {
	expect((await request.get('/no-such-page')).status()).toBe(404);
	// A form post (same origin, as a browser sends it) and a JSON post.
	const form = await request.post('/no-such-page', { form: { a: '1' }, headers: { origin: WEB } });
	expect(form.status()).toBe(404);
	const json = await request.post('/no-such-page', { data: { a: 1 } });
	expect(json.status()).toBe(404);
});

test('the client tab is open first; a refused Google account opens the team tab @ci', async ({ page }) => {
	await open(page, '/sign-in');
	await expect(page.getByRole('tab', { name: 'I am a client or freelancer' })).toHaveAttribute('data-state', 'active');
	await expect(page.getByLabel('Email or WhatsApp number')).toBeVisible();

	await open(page, '/sign-in?error=not_invited');
	await expect(page.getByRole('tab', { name: 'I work at Xperienz' })).toHaveAttribute('data-state', 'active');
	await expect(page.getByText('That account has no access yet')).toBeVisible();
});

test('keyboard-only sign-in with a visible focus ring on every control', async ({
	page,
	request
}) => {
	await open(page, '/sign-in');
	const id = page.getByLabel('Email or WhatsApp number');
	const submit = page.getByRole('button', { name: 'Send me a code' });

	// Tab until the identifier field has focus, then type.
	for (let i = 0; i < 10 && !(await id.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(id).toBeFocused();
	await expect(id).toHaveCSS('outline-color', FOCUS);
	await expect(id).toHaveCSS('outline-style', 'solid');
	await page.keyboard.type(seed.client_email);
	const before = await latestCode(request, seed.client_email);

	for (let i = 0; i < 6 && !(await submit.evaluate((el) => el === document.activeElement)); i++) {
		await page.keyboard.press('Tab');
	}
	await expect(submit).toBeFocused();
	await expect(submit).toHaveCSS('outline-color', FOCUS);
	await page.keyboard.press('Enter');

	await expect(page).toHaveURL(/\/sign-in\/code/);
	const code = page.getByLabel('6-digit code');
	await expect(code).toBeFocused();
	await expect(code).toHaveCSS('outline-color', FOCUS);
	let fresh = before;
	for (let i = 0; i < 40 && (!fresh || fresh === before); i++) {
		await new Promise((r) => setTimeout(r, 250));
		fresh = await latestCode(request, seed.client_email);
	}
	await page.keyboard.type(fresh ?? '');
	// One project: it opens directly (redesign, spec 4).
	await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}$`));
	await expect(page.getByRole('heading', { level: 1 })).toHaveText('Alpha');
});

test('return_to can never leave the site @ci', async ({ page, request }) => {
	await open(page, '/sign-in?return_to=//evil.example');
	await signIn(page, request, seed.client_email);
	await expect(page).toHaveURL(`${WEB}/projects/${seed.project_visible}`);
});

test('signing out returns to the sign-in page', async ({ page, request }) => {
	await open(page, '/sign-in');
	await signIn(page, request, seed.client_email);
	// One project: it opens directly (redesign, spec 4).
	await expect(page).toHaveURL(new RegExp(`/projects/${seed.project_visible}$`));
	await page.getByTestId('account').click();
	await page.getByRole('menuitem', { name: 'Sign out' }).click();
	await expect(page).toHaveURL(/\/sign-in/);
	await open(page, '/');
	await expect(page).toHaveURL(/\/sign-in\?return_to=/);
});

test.describe('inside WhatsApp', () => {
	test.use({ userAgent: 'Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 WhatsApp/2.24.5' });

	test('whatsapp in-app hint shows and can be dismissed', async ({ page }) => {
		await open(page, '/sign-in');
		const hint = page.getByTestId('inapp-hint');
		await expect(hint).toBeVisible();
		await expect(hint).toContainText('open in Chrome/Safari');
		await hint.getByRole('button', { name: 'Dismiss' }).click();
		await expect(hint).toBeHidden();
	});
});

test('no hint in a normal browser', async ({ page }) => {
	await open(page, '/sign-in');
	await expect(page.getByTestId('inapp-hint')).toHaveCount(0);
});

// Gate P-2: an Admin clears a person's sign-in lock from People (audited); the wrong codes are
// forgotten and the person signs in. (Reaching the daily ceiling itself takes 20 wrong codes
// over an hour of send limits: the API tests cover it with a fake clock.)
test('admin clears a sign-in lock from People', async ({ page, browser, request }) => {
	await open(page, '/sign-in');
	const code = await requestCode(page, request, seed.client_email);
	const wrong = String((Number(code) + 1) % 1_000_000).padStart(6, '0');
	for (let i = 0; i < 3; i++) {
		await page.getByLabel('6-digit code').fill(wrong);
		await expect(page.getByText(/That code didn't work\./)).toBeVisible();
		// Each answer clears the field: wait for it before the next guess.
		await expect(page.getByLabel('6-digit code')).toHaveValue('');
	}

	const admin = await (await browser.newContext({ baseURL: WEB })).newPage();
	const signed = await admin.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } });
	expect(signed.status()).toBe(204);
	await open(admin, '/settings/people');
	const row = admin.getByRole('listitem').filter({ hasText: seed.client_email });
	await row.getByRole('button', { name: /^More for / }).click();
	await admin.getByRole('menuitem', { name: 'Clear sign-in lock' }).click();
	await expect(
		admin.getByTestId('toast').filter({ hasText: 'can sign in again: their wrong codes were cleared.' })
	).toBeVisible();
	await admin.context().close();

	await page.getByLabel('6-digit code').fill(code);
	await expect(page).not.toHaveURL(/\/sign-in/);
});

// FX1 (SEC-1): many wrong codes across browsers slow a new browser down; the page says how long
// to wait and keeps the code, which was not checked.
test('a slowed-down sign-in says how long to wait and keeps the code', async ({ page }) => {
	await page.route('**/api/auth/code/verify', (route) =>
		route.fulfill({
			status: 429,
			headers: { 'content-type': 'application/json', 'retry-after': '30' },
			body: JSON.stringify({ error: 'rate_limited', limit: 'signin', retry_after: 30 })
		})
	);
	await open(page, '/sign-in');
	await page.getByLabel('Email or WhatsApp number').fill('nobody@example.com');
	await page.getByRole('button', { name: 'Send me a code' }).click();
	await expect(page).toHaveURL(/\/sign-in\/code/);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByLabel('6-digit code').fill('123456');
	await expect(page.getByRole('alert')).toHaveText(
		'Several wrong codes have been entered for this account. Wait 30 seconds, then enter your code again.'
	);
	await expect(page.getByLabel('6-digit code')).toHaveValue('123456');
});
