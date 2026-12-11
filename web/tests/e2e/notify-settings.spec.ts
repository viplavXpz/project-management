/**
 * Plan 7 S5: the bell, `/n/{id}`, the notification settings page, the first-sign-in WhatsApp
 * notice and the time zone. Notices are seeded through `POST /api/test/notify/notice` (no
 * engine involved); the engine's own behaviour is covered by notify-review.spec.ts.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { reviewFixture, seed, signInAs, type ReviewFixture } from './review-helpers';
import { pickOption } from './controls';

test.use({ baseURL: WEB });

function freshPhone() {
	return `+9197${String(Math.floor(Math.random() * 1e8)).padStart(8, '0')}`;
}

async function notice(
	request: APIRequestContext,
	email: string,
	title: string,
	extra: Record<string, unknown> = {}
): Promise<string> {
	const res = await request.post(`${API}/api/test/notify/notice`, { data: { email, title, ...extra } });
	expect(res.ok(), `seed notice: ${await res.text()}`).toBeTruthy();
	return (await res.json()).id as string;
}

async function setup(request: APIRequestContext): Promise<ReviewFixture> {
	await seed(request);
	return reviewFixture(request, { state: 'shared' });
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

test('bell_shows_unread_and_marks_read', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	for (const title of ['First', 'Second', 'Third']) {
		await notice(request, client.email, title, { project_id: f.project_id, target: `/projects/${f.project_id}` });
	}
	await signInAs(page, client.email);
	await open(page, '/');

	const bell = page.getByRole('button', { name: 'Notifications, 3 unread' });
	await expect(bell).toBeVisible();
	await bell.click();
	const panel = page.getByRole('dialog', { name: 'Notifications' });
	await expect(panel.getByRole('link', { name: /Third/ })).toBeVisible();
	await panel.getByRole('button', { name: 'Mark all as read' }).click();
	await expect(page.getByRole('button', { name: 'Notifications', exact: true })).toBeVisible();
	await expect(panel.getByText('Unread:')).toHaveCount(0);

	// The count survives a reload: it is read on the server.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('button', { name: 'Notifications', exact: true })).toBeVisible();
});

test('category_filter_applies_at_once', async ({ page, request }) => {
	const f = await setup(request);
	await signInAs(page, f.client_lead!.email);
	await open(page, '/notifications');
	await expect(page.getByRole('button', { name: 'Apply' })).toHaveCount(0);
	await pickOption(page.getByLabel('Show'), 'Reviews');
	// Choosing shows that category at once: there is no button to press.
	await expect(page).toHaveURL(/\/notifications\?category=reviews$/);
});

test('notice_link_lands_on_target', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	const id = await notice(request, client.email, 'Version ready', {
		project_id: f.project_id,
		target: `/projects/${f.project_id}`
	});
	await signInAs(page, client.email);
	await open(page, `/n/${id}`);
	await expect(page).toHaveURL(new RegExp(`/projects/${f.project_id}$`));
	// Following the link marked it read.
	const unread = await (await page.request.get('/api/me/notices/unread')).json();
	expect(unread.count).toBe(0);

	// An id that is not a notice, or not for a page the person may open, is the same not-found.
	const res = await page.request.get(`/api/notify/link/00000000-0000-4000-8000-000000000000`);
	expect(res.status()).toBe(404);
});

test('mute_email_for_reviews', async ({ page, request }) => {
	const f = await setup(request);
	await signInAs(page, f.client_lead!.email);
	await open(page, '/settings/notifications');
	// Topics are one click away ("Choose topics"); the page starts with the two ways of reaching you.
	await expect(page.getByRole('heading', { name: 'Notifications', level: 1 })).toBeVisible();
	// Email is words, not a switch that does nothing.
	await expect(page.getByTestId('email-always')).toHaveText('Always on');
	await expect(page.getByRole('switch', { name: 'Email', exact: true })).toHaveCount(0);
	await expect(page.getByRole('switch', { name: 'Email for Reviews' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Choose topics' }).click();

	const email = page.getByRole('switch', { name: 'Email for Reviews' });
	await expect(email).toBeChecked();
	await email.click();
	await expect(email).not.toBeChecked();
	await expect(page.getByTestId('toast').filter({ hasText: 'Saved' }).first()).toBeVisible();

	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: 'Choose topics' }).click();
	await expect(page.getByRole('switch', { name: 'Email for Reviews' })).not.toBeChecked();
	// Muting one channel leaves the others.
	await expect(page.getByRole('switch', { name: 'Email for Review rounds' })).toBeChecked();
	await expect(page.getByText('Quiet hours: 9 pm – 9 am (your time)')).toBeVisible();
});

test('cannot_turn_off_last_channel_for_recorded', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	const phone = await request.post(`${API}/api/test/notify/informed`, {
		data: { email: client.email, phone: freshPhone() }
	});
	expect(phone.ok()).toBeTruthy();
	await signInAs(page, client.email);
	await open(page, '/settings/notifications');
	await page.getByRole('button', { name: 'Choose topics' }).click();

	const wa = page.getByRole('switch', { name: 'WhatsApp for Decisions recorded for you' });
	const mail = page.getByRole('switch', { name: 'Email for Decisions recorded for you' });
	await expect(mail).toBeEnabled();
	await wa.click();
	await expect(wa).not.toBeChecked();
	// Email is now the last way of reaching them for this category: it cannot be turned off.
	await expect(mail).toBeDisabled();
	await expect(page.getByText('At least one way of reaching you has to stay on for this.')).toBeVisible();
	// The server says the same if asked directly.
	const res = await page.request.put('/api/me/notify/prefs', {
		data: { category: 'recorded_for_you', channel: 'email', on: false }
	});
	expect(res.status()).toBe(422);
	expect((await res.json()).error).toBe('last_channel');
});

test('whatsapp_notice_on_first_sign_in', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	const give = await request.post(`${API}/api/test/notify/phone`, {
		data: { email: client.email, phone: freshPhone() }
	});
	expect(give.ok()).toBeTruthy();
	await signInAs(page, client.email);
	await open(page, '/');

	const banner = page.getByRole('region', { name: 'Updates also come to your WhatsApp' });
	await expect(banner).toBeVisible();
	await banner.getByRole('button', { name: 'Turn off WhatsApp' }).click();
	await expect(banner).toBeHidden();

	// It shows once, and the choice stuck.
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('region', { name: 'Updates also come to your WhatsApp' })).toHaveCount(0);
	await open(page, '/settings/notifications');
	await expect(page.getByRole('switch', { name: 'WhatsApp', exact: true })).not.toBeChecked();
});

test('time_zone_is_taken_from_the_browser', async ({ browser, request }) => {
	const f = await setup(request);
	const context = await browser.newContext({ baseURL: WEB, timezoneId: 'Europe/London' });
	const page = await context.newPage();
	await signInAs(page, f.client_lead!.email);
	await open(page, '/');
	await expect
		.poll(async () => (await (await page.request.get('/api/me/notify')).json()).time_zone)
		.toEqual({ tz: 'Europe/London', source: 'browser' });

	// A zone chosen on the settings page is kept over what the browser says.
	await open(page, '/settings/notifications');
	await pickOption(page.getByLabel('Your time zone'), /^Dubai/);
	await expect(page.getByText('You chose this time zone.')).toBeVisible();
	await open(page, '/');
	const tz = (await (await page.request.get('/api/me/notify')).json()).time_zone;
	expect(tz).toEqual({ tz: 'Asia/Dubai', source: 'manual' });
	await context.close();
});

test('settings_at_375_has_no_horizontal_scroll', async ({ page, request }) => {
	const f = await setup(request);
	await signInAs(page, f.client_lead!.email);
	await page.setViewportSize({ width: 375, height: 812 });
	await open(page, '/settings/notifications');
	await page.getByRole('button', { name: 'Choose topics' }).click();
	await expect(page.getByRole('switch', { name: 'Email for Reviews' })).toBeVisible();
	const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(overflow).toBeLessThanOrEqual(0);
});

test('forwarded_notice_link_asks_to_sign_in', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	const id = await notice(request, client.email, 'Version ready', {
		project_id: f.project_id,
		target: `/projects/${f.project_id}`
	});
	// Signed out: the link never signs anyone in; it asks, then comes back.
	await page.goto(`/n/${id}`);
	await expect(page).toHaveURL(/\/sign-in\?return_to=/);
	expect(decodeURIComponent(new URL(page.url()).searchParams.get('return_to') ?? '')).toBe(`/n/${id}`);

	await signInAs(page, client.email);
	await open(page, `/n/${id}`);
	await expect(page).toHaveURL(new RegExp(`/projects/${f.project_id}$`));
});

// The redesign: Settings, Notifications, the bell and the unsubscribe page, at 1440 and 390 px.
for (const [name, size] of [
	['desktop', { width: 1440, height: 900 }],
	['phone', { width: 390, height: 844 }]
] as const) {
	test.describe(name, () => {
		test.use({ viewport: size });

		async function clean(page: Page, what: string, within = 'html') {
			const axe = await new AxeBuilder({ page }).include(within).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
			expect(axe.violations, `${what}: ${JSON.stringify(axe.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]))}`).toEqual([]);
			expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${what} fits`).toBeLessThanOrEqual(0);
		}

		test(`${name}: settings_and_its_topics_pass_axe_and_fit`, async ({ page, request }) => {
			const f = await setup(request);
			await signInAs(page, f.client_lead!.email);
			await open(page, '/settings/notifications');
			await expect(page.getByRole('switch', { name: 'WhatsApp', exact: true })).toHaveCount(1);
			await clean(page, 'settings');
			await page.getByRole('button', { name: 'Choose topics' }).click();
			await expect(page.getByRole('switch', { name: 'Email for Reviews' })).toBeVisible();
			await clean(page, 'settings with topics');
		});

		test(`${name}: notifications_and_the_bell_pass_axe_and_fit`, async ({ page, request }) => {
			const f = await setup(request);
			const client = f.client_lead!;
			for (const title of ['First', 'Second']) {
				await notice(request, client.email, title, { project_id: f.project_id, target: `/projects/${f.project_id}` });
			}
			await signInAs(page, client.email);
			await open(page, '/notifications');
			await expect(page.getByRole('heading', { name: 'Notifications', level: 1 })).toBeVisible();
			await expect(page.getByRole('link', { name: /Second/ })).toBeVisible();
			await clean(page, 'notifications');
			// The bell is a dot, its name has the count, and the panel passes axe.
			await expect(page.getByTestId('notice-count')).toBeVisible();
			await page.getByRole('button', { name: 'Notifications, 2 unread' }).click();
			await expect(page.getByRole('dialog', { name: 'Notifications' })).toBeVisible();
			// The panel fades in: measure its final colours.
			await page.evaluate(() => Promise.allSettled(document.getAnimations().map((a) => a.finished)));
			await clean(page, 'bell panel', '[role="dialog"]');
		});

		test(`${name}: unsubscribe_passes_axe_and_fits`, async ({ page, request }) => {
			const f = await setup(request);
			const link = await request.get(
				`${API}/api/test/notify/unsubscribe-link?email=${encodeURIComponent(f.client_lead!.email)}&category=reviews`
			);
			const { path } = (await link.json()) as { path: string };
			await page.goto(path);
			await page.locator('html[data-hydrated]').waitFor();
			await expect(page.getByRole('heading', { name: 'Stop review emails?' })).toBeVisible();
			await clean(page, 'unsubscribe');
			await page.getByTestId('unsub-button').click();
			await expect(page.getByTestId('unsub-done')).toBeVisible();
			await clean(page, 'unsubscribe done');
		});
	});
}

test('notifications_are_a_plain_list_and_mark_all_read_keeps_the_page', async ({ page, request }) => {
	const f = await setup(request);
	const client = f.client_lead!;
	await notice(request, client.email, 'Version 1 is ready', { project_id: f.project_id, target: `/projects/${f.project_id}` });
	await signInAs(page, client.email);
	await open(page, '/notifications');
	const list = page.getByRole('list').filter({ hasText: 'Version 1 is ready' });
	await expect(list.getByRole('link', { name: /Version 1 is ready/ })).toContainText('Unread');
	// No box round the list, and no chain of middle dots in a notice's line.
	await expect(page.locator('.card')).toHaveCount(0);
	await expect(list).not.toContainText('·');
	await page.getByRole('button', { name: 'Mark all as read' }).click();
	await expect(page.getByTestId('toast').filter({ hasText: 'All marked as read' })).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Notifications', level: 1 })).toBeFocused();
	await expect(list).not.toContainText('Unread');
});
