// Faults the owner found walking the redesign on 12 Dec 2026, one test each:
//  1. a failed Google sign-in said nothing;
//  2. "Wrap up the last call first" had no way to that call;
//  3. a lead's tabs jumped when a shorter tab opened while scrolled down (now: Activity's filters and
//     its Note / WhatsApp / Email switch stay put when one is pressed);
//  4. Parked's two controls moved sideways when the first lead was ticked;
//  5. pages left all the spare width of a wide monitor on the right;
//  6. the People list's Country filter (no browser test existed).
//
// From web/:  npx playwright test owner-walk-fixes
import { expect, test, type Page } from '@playwright/test';
import { pickOption } from './controls';
import { goTo, sidebar } from './nav';
import { signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });

let world: UxWorld;
test.beforeEach(async ({ request }) => {
	world = await uxWorld(request);
});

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

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

test('a failed Google sign-in says why, on the team tab', async ({ page }) => {
	await open(page, '/sign-in?error=google_unavailable');
	await expect(page.getByTestId('google-error')).toHaveText('Google sign-in is not working right now. Try again in a minute.');
	await expect(page.getByRole('link', { name: 'Sign in with Google' })).toBeVisible();

	await open(page, '/sign-in?error=not_invited');
	await expect(page.getByTestId('google-error')).toHaveText('That account has no access yet. Ask your contact at the studio to invite you.');

	await open(page, '/sign-in');
	await expect(page.getByTestId('google-error')).toHaveCount(0);
});

test('"Wrap up the last call first" links to the lead whose call waits', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await noDialler(page);
	await signInAs(page, world.people.rep.email);
	const mine = ((await (await page.request.get('/api/sales/people?limit=20')).json()) as { items: { id: string; name: string }[] }).items;
	const [first, second] = mine;

	await open(page, `/sales/people/${first.id}`);
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();

	// On to another lead inside the app (a reload would bring the rep back to the first one).
	await goTo(page, 'Leads');
	// Leads (was People) is a table now: the name in the row is the link.
	await page.getByTestId('table-row').filter({ hasText: second.name }).getByRole('link', { name: second.name, exact: true }).click();
	await expect(page.getByRole('heading', { name: second.name, level: 1 })).toBeVisible();
	await expect(page.getByTestId('call-main')).toHaveAttribute('aria-disabled', 'true');
	// The reason, then the way to that call (the link sits in the same line).
	await expect(page.getByTestId('call-reason')).toHaveText(/^Wrap up the last call first/);

	const go = page.getByTestId('call-go');
	await expect(go).toHaveText(`Open ${first.name}`);
	await go.click();
	await expect(page).toHaveURL(new RegExp(`/sales/people/${first.id}`));
	await expect(page.getByRole('heading', { name: first.name, level: 1 })).toBeVisible();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
});

test('a lead\'s Activity: the Show list and the writing switch stay where they are, and the channel choice is on screen once', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, world.people.rep.email);
	await open(page, `/sales/people/${world.detail.sales_person}`);
	// Owner, 17 Dec: Calls, WhatsApp and Email showed on top (filter chips) and again just below
	// (the box's switch). Now filtering is one list named Show; choosing what to write is the box.
	const filters = page.getByTestId('activity-filter');
	const writes = page.getByRole('group', { name: 'Write', exact: true });
	await expect(filters).toBeVisible();
	await expect(writes).toBeVisible();
	await expect(filters).toHaveAccessibleName('Show');
	const activity = page.getByTestId('activity');
	// A channel that is off reads "Email, not available" to a screen reader (the CI rep has no
	// Google connection), so the switch's buttons are found by test id, not by their exact name.
	for (const [name, id] of [['Note', 'compose-note'], ['WhatsApp', 'compose-whatsapp'], ['Email', 'compose-email']] as const) {
		await expect(activity.getByRole('button', { name: new RegExp(`^${name}\\b`) }), `${name} is one control`).toHaveCount(1);
		await expect(writes.getByTestId(id)).toHaveCount(1);
		await expect(writes.getByTestId(id)).toHaveAccessibleName(new RegExp(`^${name}\\b`));
	}
	await expect(activity.getByRole('button', { name: /^(Calls|Notes|Changes)\b/ })).toHaveCount(0);
	await expect(page.getByRole('group', { name: 'Show', exact: true })).toHaveCount(0);

	// Scrolled a little when the page is long enough, so the rows sit low in the window, as for a
	// person reading a long history (never to the very end: the click itself would scroll it back).
	await filters.evaluate((el) => window.scrollTo(0, Math.max(0, Math.min(el.getBoundingClientRect().top + window.scrollY - 300, 200))));
	const top = async (row: typeof filters) => Math.round((await row.boundingBox())!.y);
	const filtersBefore = await top(filters);
	const writesBefore = await top(writes);

	for (const name of ['Calls', 'WhatsApp', 'Email', 'Notes', 'Changes', 'Everything']) {
		await filters.click();
		await page.getByRole('option', { name: new RegExp(`^${name}`) }).click();
		await expect(filters).toContainText(name);
		await expect(page.getByRole('option')).toHaveCount(0);
		// The list under the row is a different length now: give the page time to settle before measuring.
		await page.waitForTimeout(300);
		expect(Math.abs((await top(filters)) - filtersBefore), `the Show list moved when ${name} was chosen`).toBeLessThanOrEqual(2);
		expect(Math.abs((await top(writes)) - writesBefore), `the writing switch moved when ${name} was chosen`).toBeLessThanOrEqual(2);
	}
	for (const id of ['compose-whatsapp', 'compose-email', 'compose-note']) {
		await page.getByTestId(id).click();
		await expect(page.getByTestId(id)).toHaveAttribute('aria-pressed', 'true');
		await page.waitForTimeout(400);
		expect(Math.abs((await top(filters)) - filtersBefore), `the Show list moved when ${id} was pressed`).toBeLessThanOrEqual(2);
		expect(Math.abs((await top(writes)) - writesBefore), `the writing switch moved when ${id} was pressed`).toBeLessThanOrEqual(2);
	}
});

test('Parked: the two controls do not move when the first lead is ticked', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/sales/today');
	await goTo(page, 'Parked');
	await expect(page.getByTestId('parked-row').first()).toBeVisible();

	const places = async () =>
		Promise.all(
			['parked-to', 'parked-bring-back', 'parked-close-as', 'parked-close'].map(async (id) => {
				const b = (await page.getByTestId(id).boundingBox())!;
				return [Math.round(b.x), Math.round(b.y)];
			})
		);
	const firstRow = async () => Math.round((await page.getByTestId('parked-row').first().boundingBox())!.y);

	const before = await places();
	const rowBefore = await firstRow();
	await page.getByTestId('parked-row').first().getByRole('checkbox').check();
	await expect(page.getByText('1 lead selected')).toBeVisible();
	expect(await places()).toEqual(before);
	expect(await firstRow()).toBe(rowBefore);

	await page.getByTestId('parked-all').check();
	expect(await places()).toEqual(before);
	await page.getByTestId('parked-all').uncheck();
	expect(await places()).toEqual(before);
	await expect(page.getByText('Select leads to bring them back or close them.')).toBeVisible();
});

test('a wide window: pages start at the same left edge, with spare width on the right; a table page is centred', async ({ page }) => {
	await page.setViewportSize({ width: 1920, height: 1080 });
	await signInAs(page, world.people.admin.email);
	// UX 3.1: the pages that are not tables start at the same left edge, so the title never jumps
	// between neighbouring pages (it was each page centred on its own). A table page (18 Dec) is
	// centred in the area instead, so it has no gap beside the sidebar and none on the other side.
	const lefts: Record<string, number> = {};
	for (const path of ['/', '/projects', '/settings/notifications']) {
		await open(page, path);
		const title = (await page.locator('#main h1').first().boundingBox())!;
		lefts[path] = Math.round(title.x);
		const gaps = await page.evaluate(() => {
			const main = document.getElementById('main')!.getBoundingClientRect();
			const area = document.getElementById('main')!.parentElement!.getBoundingClientRect();
			return { left: Math.round(main.left - area.left), right: Math.round(area.right - main.right) };
		});
		// Narrow pages leave the spare width on the right, not on both sides.
		expect(gaps.right, `${path}: spare width on the right ${JSON.stringify(gaps)}`).toBeGreaterThan(50);
	}
	for (const [path, x] of Object.entries(lefts)) expect(Math.abs(x - lefts['/']), `${path}: ${JSON.stringify(lefts)}`).toBeLessThanOrEqual(2);
	// A table page on an ultra-wide window: the spare width is shared, not all on one side.
	const gapsOf = () =>
		page.evaluate(() => {
			const main = document.getElementById('main')!.getBoundingClientRect();
			const area = document.getElementById('main')!.parentElement!.getBoundingClientRect();
			return { left: Math.round(main.left - area.left), right: Math.round(area.right - main.right) };
		});
	await page.setViewportSize({ width: 2560, height: 1080 });
	await open(page, '/sales/people');
	const ultra = await gapsOf();
	expect(ultra.left, `People at 2560: ${JSON.stringify(ultra)}`).toBeGreaterThan(50);
	expect(Math.abs(ultra.left - ultra.right), `People at 2560: ${JSON.stringify(ultra)}`).toBeLessThanOrEqual(2);
	// At 1920 the table has no gap beside the sidebar worth the name.
	await page.setViewportSize({ width: 1920, height: 1080 });
	await open(page, '/sales/people');
	expect((await gapsOf()).left, 'People at 1920: no gap beside the sidebar').toBeLessThanOrEqual(40);
	// With no spare width the page starts beside the sidebar, as before.
	await page.setViewportSize({ width: 1280, height: 720 });
	await open(page, '/');
	const side = (await sidebar(page).boundingBox())!;
	const main = (await page.locator('#main').boundingBox())!;
	expect(Math.round(main.x - (side.x + side.width))).toBeLessThanOrEqual(1);
});

test('the People list\'s Country filter shows the people of that country only', async ({ page }) => {
	await page.setViewportSize({ width: 1366, height: 768 });
	await signInAs(page, world.people.admin.email);
	const made = await page.request.post('/api/sales/people', {
		data: { name: 'Omar Haddad', company_name: 'Gulf Test Trading', phones: [{ raw: '+971 50 123 4567', is_main: true }] }
	});
	expect(made.ok(), await made.text()).toBeTruthy();

	// Leads keep the markets apart (tabs, 29 Dec): the UAE lead is under International, not India.
	await open(page, '/sales/people');
	const rows = page.getByTestId('table-row');
	await expect(rows.first()).toBeVisible();
	expect(await rows.count()).toBeGreaterThan(1);
	await expect(rows.filter({ hasText: 'Omar Haddad' })).toHaveCount(0);
	await open(page, '/sales/people?market=international');
	await expect(rows.filter({ hasText: 'Omar Haddad' })).toHaveCount(1);
	const all = await rows.count();

	// People is a table: Country is a filter (Filters, Column: Country, the country ticked).
	const filterBy = async (country: string) => {
		await page.getByTestId('filters-button').click();
		await pickOption(page.getByRole('combobox', { name: 'Column' }), 'Country');
		await page.getByRole('checkbox', { name: country }).check();
		await page.getByTestId('filter-apply').click();
	};
	await filterBy('United Arab Emirates');
	await expect(page).toHaveURL(/f=country/);
	await expect(rows).toHaveCount(1);
	await expect(rows.first()).toContainText('Omar Haddad');

	// A reload keeps the choice (the address carries it).
	await page.reload();
	await page.locator('html[data-hydrated]').waitFor();
	await expect(rows.first()).toBeVisible();
	await expect(rows).toHaveCount(1);
	await expect(rows.first()).toContainText('Omar Haddad');

	// Without the filter the International tab lists them all again.
	await page.getByTestId('filter-remove').first().click();
	await expect(rows.filter({ hasText: 'Omar Haddad' })).toHaveCount(1);
	expect(await rows.count()).toBeGreaterThanOrEqual(all);

	// On the India tab, India ticked: India's people, not the UAE lead.
	await open(page, '/sales/people');
	await filterBy('India');
	await expect(rows.first()).toBeVisible();
	await expect(rows.filter({ hasText: 'Omar Haddad' })).toHaveCount(0);
});
