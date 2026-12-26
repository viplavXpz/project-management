import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';

// Plan 5 S1: the read-only studio schedule. Every test starts from the test seed (Admin Asha,
// Lead Lena, Artist Arjun) and the schedule fixture: the small one (SCH-A confirmed and recorded
// on a call, SCH-B sent, SCH-C a draft without a client login; Meera double-booked; a holiday
// three days from today) unless it says big.
test.use({ baseURL: WEB });

interface Seed {
	lead_email: string;
	artist_email: string;
}
interface Small {
	today: string;
	lead_email: string;
	people: Record<string, { id: string; email: string }>;
	milestones: Record<string, string>;
	tasks: Record<string, string>;
	holiday: string;
	double_booked: { person: string; start: string; end: string };
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`${API}/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function fixture<T>(page: Page, size: 'small' | 'big'): Promise<T> {
	const res = await page.request.post(`${API}/api/test/schedule-fixture`, { data: { size } });
	expect(res.ok(), `the schedule fixture (${size}) must succeed: ${await res.text()}`).toBeTruthy();
	return res.json();
}

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, query = '') {
	await page.goto(`/schedule${query}`);
	await page.locator('html[data-hydrated]').waitFor();
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
function short(day: string): string {
	const [, m, d] = day.split('-').map(Number);
	return `${d} ${MONTHS[m - 1]}`;
}
function addDays(day: string, n: number): string {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d + n)).toISOString().slice(0, 10);
}

test('lead_sees_people_rows_and_double_booking_text @ci', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await signInAs(page, seed.lead_email);
	await open(page, `?from=${addDays(fx.today, -3)}`);
	await expect(page.getByRole('link', { name: 'Schedule' })).toHaveAttribute('aria-current', 'page');
	await expect(page.getByRole('group', { name: 'Rows' }).getByRole('button', { name: 'By person' })).toHaveAttribute('aria-pressed', 'true');
	const meera = page.getByRole('group', { name: 'Meera' });
	await expect(meera).toBeVisible();
	await expect(page.getByRole('group', { name: 'Ravi' })).toBeVisible();
	await expect(page.getByRole('group', { name: 'Kavya' })).toContainText('Freelancer');
	await expect(meera).toContainText('1 double-booked stretch');
	await expect(meera.locator('[data-double-booked]').first()).toContainText('Double-booked');
	await expect(meera.getByRole('button', { name: /Animation, milestone of Orbit spot, .*Meera, double-booked/ })).toBeVisible();
	// Dates are IST, and say so.
	await expect(page.getByText('Dates are IST').first()).toBeVisible();
	// The unassigned task waits in the tray, folded to one line until shown (round 4, ui 9).
	await page.getByTestId('tray-toggle').click();
	await expect(page.getByRole('region', { name: /Unassigned/ })).toContainText('Comp');
	// Clicking a bar opens its details, in words.
	await meera.getByRole('button', { name: /^Animation,/ }).click();
	const details = page.getByRole('dialog', { name: 'Change: Animation' });
	await expect(details).toContainText('Double-booked');
	await expect(details).toContainText('working days');
	await page.keyboard.press('Escape');
	await expect(details).toBeHidden();
	await expect(meera.getByRole('button', { name: /^Animation,/ })).toBeFocused();
	const axe = await new AxeBuilder({ page }).include('main').analyze();
	expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(' | ')}`)).toEqual([]);
});

test('by_project_shows_health_and_turn', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await signInAs(page, seed.lead_email);
	await open(page, `?from=${addDays(fx.today, -3)}`);
	await page.getByRole('group', { name: 'Rows' }).getByRole('button', { name: 'By project' }).click();
	await expect(page).toHaveURL(/view=project/);
	const b = page.getByRole('group', { name: 'Orbit spot' });
	await expect(b).toBeVisible();
	await expect(b).toContainText('Client');
	const c = page.getByRole('group', { name: 'Atlas reel' });
	await expect(c).toContainText('Studio');
	// A split milestone shows as a band with its tasks beneath it.
	const a = page.getByRole('group', { name: 'Lumen film' });
	await expect(a.getByRole('button', { name: /^Lighting, task of Lumen film/ })).toBeVisible();
	// The "waiting on client" count is the studio home's (Waiting on clients), not repeated here: the title
	// says Schedule and, when there is one, who is double-booked.
	await expect(page.getByText(/waiting on client/)).toHaveCount(0);
});

test('agreed_tooltip_says_recorded_on_a_call', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await signInAs(page, seed.lead_email);
	await open(page, `?view=project&from=${addDays(fx.today, -3)}`);
	const a = page.getByRole('group', { name: 'Lumen film' });
	const reviewEnd = addDays(fx.today, 9);
	const diamond = a.locator(`[data-agreed="${reviewEnd}"]`);
	await diamond.hover();
	await expect(page.getByRole('tooltip')).toContainText(
		`Client date ${short(reviewEnd)}. Agreed for the client on a call, ${short(fx.today)}`
	);
	// The bar's own name says it too, for keyboard and screen-reader users.
	await expect(a.getByRole('button', { name: new RegExp(`^Layout review, review of Lumen film, .*client date`) })).toBeVisible();
	// The change waiting on the delivery is marked.
	await a.getByRole('button', { name: /^Final delivery,.*change waiting for the client/ }).click();
	await expect(page.getByRole('dialog', { name: 'Change: Final delivery' })).toContainText(
		`Change waiting for the client: → ${short(addDays(fx.today, 23))}`
	);
});

test('holiday_is_shaded_and_named', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await signInAs(page, seed.lead_email);
	await open(page, `?from=${addDays(fx.today, -3)}`);
	await expect(page.locator(`[data-shade="${fx.holiday}"]`)).toHaveCount(1);
	const head = page.locator(`[data-holiday="${fx.holiday}"]`);
	await expect(head).toHaveAttribute('aria-label', `Holiday: Studio holiday, ${short(fx.holiday)}`);
	await head.hover();
	await expect(page.getByRole('tooltip')).toContainText('Studio holiday');
	await page.getByRole('button', { name: 'Legend' }).click();
	await expect(page.getByRole('note', { name: 'Legend' })).toContainText(`${short(fx.holiday)} Studio holiday`);
});

test('artist_gets_not_found @ci', async ({ page }) => {
	await fixture<Small>(page, 'small');
	await signInAs(page, seed.artist_email);
	await page.goto('/');
	await page.locator('html[data-hydrated]').waitFor();
	await expect(page.getByRole('link', { name: 'Schedule' })).toHaveCount(0);
	const res = await page.goto('/schedule');
	expect(res?.status()).toBe(404);
	const api = await page.request.get(`/api/schedule?from=2026-12-01&to=2026-12-14`);
	expect(api.status()).toBe(404);
});

test('phone_shows_the_list', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await page.setViewportSize({ width: 375, height: 812 });
	await signInAs(page, seed.lead_email);
	await open(page);
	const list = page.locator('[data-schedule-list]');
	await expect(list).toBeVisible();
	await expect(page.locator('[data-timeline]')).toBeHidden();
	const meera = list.getByRole('region', { name: 'Meera' });
	await expect(meera.getByRole('button', { name: /^Animation, Orbit spot, / })).toContainText('Orbit spot');
	await expect(meera.getByRole('button', { name: /^Animation, Orbit spot, / })).toContainText('Double-booked');
	await expect(meera.getByRole('button', { name: /^Animation, Orbit spot, / })).toContainText('working days');
	await expect(list).toContainText(`${short(fx.holiday)} Studio holiday`);
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
	// Four weeks at a time.
	await list.getByRole('button', { name: 'Later' }).click();
	await list.getByRole('button', { name: 'Earlier' }).click();
	await meera.getByRole('button', { name: /^Animation, Orbit spot, / }).click();
	await expect(page.getByRole('dialog', { name: 'Change: Animation' })).toBeVisible();
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('keyboard_roving_focus_reads_bar_names', async ({ page }) => {
	const fx = await fixture<Small>(page, 'small');
	await signInAs(page, seed.lead_email);
	await open(page, `?from=${addDays(fx.today, -3)}`);
	const bars = page.locator('[data-timeline] [data-bar]');
	await expect(bars.first()).toBeVisible();
	// Exactly one bar is in the tab order.
	await expect(page.locator('[data-timeline] [data-bar][tabindex="0"]')).toHaveCount(1);
	await page.locator('[data-timeline] [data-bar][tabindex="0"]').focus();
	const name = async () => page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? '');
	const first = await name();
	expect(first).toMatch(/, (milestone|task|review|delivery) of /);
	await page.keyboard.press('ArrowDown');
	const below = await name();
	expect(below).not.toBe(first);
	await page.keyboard.press('ArrowUp');
	expect(await name()).toBe(first);
	await page.keyboard.press('End');
	await page.keyboard.press('Home');
	expect(await name()).toMatch(/ of /);
	await page.keyboard.press('Enter');
	await expect(page.getByRole('dialog', { name: /^(Details|Change): / })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.locator('[data-timeline] [data-bar][tabindex="0"]')).toBeFocused();
});

test('year_zoom_renders_a_bounded_dom', async ({ page }) => {
	test.setTimeout(120_000);
	const big = await fixture<{ from: string; today: string }>(page, 'big');
	await signInAs(page, seed.lead_email);
	await page.setViewportSize({ width: 1280, height: 900 });
	await open(page, `?zoom=year&from=${big.from}`);
	const timeline = page.locator('[data-timeline]');
	await expect(timeline.locator('[data-bar]').first()).toBeVisible();
	let most = 0;
	let fetches = 0;
	page.on('request', (r) => {
		if (r.url().includes('/api/schedule?')) fetches++;
	});
	for (let step = 0; step < 12; step++) {
		await timeline.evaluate((el, s) => {
			el.scrollLeft = s * 120;
			el.scrollTop = (s % 4) * 200;
		}, step);
		await page.waitForTimeout(250);
		const n = await timeline.locator('[data-bar]').count();
		most = Math.max(most, n);
		expect(n, `bars in the DOM at step ${step}`).toBeLessThanOrEqual(1500);
	}
	console.log(`year zoom: at most ${most} bars in the DOM, ${fetches} window fetches while scrolling`);
	// Scrolling refetches as the view moves, never in a loop.
	await page.waitForTimeout(1000);
	const settled = fetches;
	await page.waitForTimeout(1000);
	expect(fetches).toBe(settled);
});
