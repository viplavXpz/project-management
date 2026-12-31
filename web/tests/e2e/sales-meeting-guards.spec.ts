/**
 * Guards on a lead's meeting: an odd hour saved without booking offers the afternoon; a meeting
 * time with nothing booked is warned about with Book meeting; leaving Meeting scheduled with a
 * booked meeting asks to keep or cancel it.
 *
 * The last test (@integration) books through the fake Google (`SALES_GOOGLE_FAKE=1`); the trip to
 * the consent page is answered here, as in `sales-email-meetings`. Nothing leaves this machine.
 */
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
import { hydrated, istDay, noDialler, noTopUp } from './sales-crawl-world';
import { localOnly, salesFixture, signInAs, type SalesFixture } from './sales-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB, timezoneId: 'Asia/Kolkata' });

let f: SalesFixture;

test.beforeEach(async ({ context, request, page }) => {
	await localOnly(context);
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	f = await salesFixture(request);
	await noTopUp(page);
	await noDialler(page);
});

const mine = () => f.people.filter((p) => p.owner_id === f.rep_a.id);

type Lead = { status: string; meeting_at: string | null; updated_at: string };
const lead = async (page: Page, id: string) => (await (await page.request.get(`/api/sales/people/${id}`)).json()) as Lead;

/** Signed in as the rep, the lead with an address and India's clock. */
async function ready(page: Page, id: string) {
	await signInAs(page, f.rep_a.email);
	const before = await lead(page, id);
	const res = await page.request.patch(`/api/sales/people/${id}`, { data: { updated_at: before.updated_at, email: 'client@example.test', time_zone: 'Asia/Kolkata' } });
	expect(res.ok(), await res.text()).toBeTruthy();
}

async function openLead(page: Page, id: string) {
	await page.goto(`/sales/people/${id}`);
	await hydrated(page);
	await expect(page.getByTestId('lead-page')).toBeVisible();
}

test('a small-hour meeting saved without booking offers the afternoon', async ({ page }) => {
	const p = mine()[0];
	await ready(page, p.id);
	await openLead(page, p.id);
	await page.getByTestId('log-outcome').click();
	const card = page.getByTestId('outcome-form');
	await card.getByTestId('status-MS').click();
	await pickDate(card.getByTestId('status-detail').getByRole('button', { name: /^Meeting day/ }).first(), istDay(3));
	await pickOption(card.getByTestId('meeting-time'), '02:00 (2 AM)');
	await card.getByTestId('wrapup-save').click();
	await expect(card.getByTestId('odd-hour-ask')).toContainText("That's 2:00 at night for you. Did you mean 2:00 PM?");
	await expect(card.getByTestId('odd-hour-keep')).toHaveText('Keep 2:00 AM');
	expect((await lead(page, p.id)).status).not.toBe('MS');
	await expect(card.getByTestId('odd-hour-use')).toHaveText('Use 2:00 PM');
	await card.getByTestId('odd-hour-use').click();
	await expect(card).toHaveCount(0);
	await expect.poll(async () => (await lead(page, p.id)).status).toBe('MS');
	expect(Date.parse((await lead(page, p.id)).meeting_at ?? '')).toBe(Date.parse(`${istDay(3)}T14:00:00+05:30`));
});

test('a meeting time with nothing booked is warned about, with Book meeting', async ({ page }) => {
	const p = mine()[1];
	await ready(page, p.id);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'MS', meeting_at: `${istDay(3)}T15:00:00+05:30` } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await openLead(page, p.id);
	const warning = page.getByTestId('meeting-unbooked');
	await expect(warning).toContainText('Meeting time set but not booked in the portal: no invite or reminders go to the client.');
	await warning.getByTestId('meeting-unbooked-book').click();
	await expect(page.getByRole('dialog', { name: 'Book a meeting' })).toBeVisible();
});

/** Connect the rep's (fake) Google from the lead's Email box. */
async function connect(page: Page, email: string, personId: string) {
	await page.route('**/api/sales/google/connect**', async (route) => {
		const res = await route.fetch({ maxRedirects: 0 });
		const to = res.headers()['location'] ?? '';
		if (!to.startsWith('https://accounts.google.com/')) return route.fulfill({ response: res });
		const state = new URL(to).searchParams.get('state') ?? '';
		await route.fulfill({
			status: 302,
			headers: { location: `${WEB}/api/sales/google/callback?code=${encodeURIComponent(email)}&state=${encodeURIComponent(state)}` }
		});
	});
	await openLead(page, personId);
	await page.getByTestId('compose-email').click();
	await page.getByTestId('email-tab').getByTestId('connect-google-button').click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${personId}\\?tab=email&google=connected$`));
}

test('leaving Meeting scheduled asks to keep or cancel the booked meeting @integration', async ({ page }) => {
	const p = mine()[2];
	await ready(page, p.id);
	await connect(page, f.rep_a.email, p.id);
	const booking = await page.request.post('/api/sales/meetings', {
		data: { person_id: p.id, at: new Date(`${istDay(3)}T15:00:00+05:30`).toISOString(), minutes: 30, team_user_ids: [] }
	});
	expect(booking.ok(), await booking.text()).toBeTruthy();
	await openLead(page, p.id);
	await expect(page.getByTestId('meeting-unbooked')).toHaveCount(0);
	await page.getByTestId('log-outcome').click();
	const card = page.getByTestId('outcome-form');
	await card.getByTestId('status-CB').click();
	await card.getByTestId('chip-Tomorrow').click();
	const choice = card.getByTestId('leave-meeting');
	await expect(choice).toContainText('This lead has a meeting on');
	await expect(choice.getByTestId('leave-meeting-keep')).not.toBeChecked();
	await expect(choice.getByTestId('leave-meeting-cancel')).not.toBeChecked();
	await expect(card.getByTestId('wrapup-save')).toHaveAttribute('aria-disabled', 'true');
	await choice.getByTestId('leave-meeting-cancel').check();
	await card.getByTestId('wrapup-save').click();
	await expect(page.getByText('Meeting cancelled', { exact: true })).toBeVisible();
	await expect.poll(async () => (await lead(page, p.id)).status).toBe('CB');
	const list = (await (await page.request.get(`/api/sales/meetings?person_id=${p.id}`)).json()) as { meetings: { state: string }[] };
	expect(list.meetings.filter((m) => m.state === 'booked')).toHaveLength(0);
});
