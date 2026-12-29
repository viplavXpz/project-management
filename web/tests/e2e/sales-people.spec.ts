/**
 * Sales CRM lane A: People, Companies and the person page. Written by lane A; run in Wave 2.
 * A rep searches and opens a person; edits the job title in place; adds a note; sets a call back
 * with "Tomorrow"; opens the phone menu with the keyboard and copies the number; the phone width
 * stacks the header with no sideways scroll; no accessibility violations.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';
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

// People and Companies are tables now (sales tables, 13 Dec): a row is `table-row`, a column
// heading is a `columnheader` with its `data-col`.
const head = (page: Page, col: string) => page.locator(`[role="columnheader"][data-col="${col}"]`);
const tableRows = (page: Page) => page.getByTestId('table-row');

/** A person of rep A, from the fixture. */
function mine() {
	return f.people.find((p) => p.owner_id === f.rep_a.id)!;
}

test('a rep searches for a person and opens them', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(tableRows(page)).toHaveCount(8);
	await page.getByTestId('people-search').fill('anita');
	await expect(tableRows(page)).toHaveCount(1);
	await page.getByRole('link', { name: 'Anita Rao' }).first().click();
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+$/);
	await expect(page.getByRole('heading', { name: 'Anita Rao', level: 1 })).toBeVisible();
});

test('Leads (was People) is a table with a title and a count, the search and its way out, and no dot (finding 4)', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Leads', level: 1 })).toBeVisible();
	await expect(tableRows(page)).toHaveCount(8);
	// The heading row: a rep has no Owner column (the lead's has one).
	for (const col of ['name', 'company', 'status', 'follow_up', 'last_note']) await expect(head(page, col)).toBeVisible();
	// Job title is not a default column for a rep either (29 Dec).
	await expect(head(page, 'job_title')).toHaveCount(0);
	await expect(head(page, 'owner')).toHaveCount(0);
	// The count sits beside the title; a search changes it to "1 of 8 leads".
	await expect(page.getByTestId('page-meta')).toContainText('8 leads');
	await expect(page.locator('[data-testid="table-row"] .dot')).toHaveCount(0);
	// Each heading starts where its cells do.
	const heads = await page.locator('[role="columnheader"]').evaluateAll((els) => els.map((e) => [e.getAttribute('data-col'), Math.round(e.getBoundingClientRect().left)] as const));
	const first = tableRows(page).first();
	for (const [col, left] of heads) {
		if (!col) continue;
		const cell = first.locator(`[data-col="${col}"]`);
		if ((await cell.count()) === 0) continue;
		expect(Math.abs(Math.round((await cell.boundingBox())!.x) - left), `the ${col} column`).toBeLessThanOrEqual(1);
	}
	// A search says so and has a way out: emptying the box.
	await page.getByTestId('people-search').fill('anita');
	await expect(tableRows(page)).toHaveCount(1);
	await expect(page.getByTestId('page-meta')).toContainText('1 of 8 leads');
	await page.getByTestId('people-search').fill('');
	await expect(tableRows(page)).toHaveCount(8);
	// Nothing found says so, and the table is still there to search again.
	await page.getByTestId('people-search').fill('zzzz-nobody');
	await expect(tableRows(page)).toHaveCount(0);
	await expect(page.getByTestId('table-empty')).toContainText('Nobody matches that search.');
	await expect(page.getByTestId('people-search')).toHaveValue('zzzz-nobody');
});

test('the sales lead\'s People list has an Owner column', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/people');
	await hydrated(page);
	await expect(head(page, 'owner')).toBeVisible();
	await expect(head(page, 'name')).toBeVisible();
});

test('the company page has no Name field, renames from its menu, and "Add website" reads as a link (finding 4)', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/companies/${p.company_id}`);
	await hydrated(page);
	const title = (await page.getByRole('heading', { level: 1 }).innerText()).trim();
	expect(title).not.toBe('');
	await expect(page.getByText('Name', { exact: true })).toHaveCount(0);
	await expect(page.getByLabel('Company name')).toHaveCount(0);
	// The details are folded to one line: open them.
	await page.getByTestId('company-details-toggle').click();
	const add = page.getByRole('button', { name: /Add website|change Website/ }).first();
	await expect(add).toBeVisible();
	if ((await add.innerText()).trim() === 'Add website') {
		// An empty detail is a quiet field with a plus in front of its prompt (the underline was dropped
		// with the redesign), and the box shows it can be written in. The plus is the kit's icon drawn
		// as a mask, not a typed "+" (UI audit 24 Dec, no. 20; round 3, 9.2).
		const plus = await add.locator('span').evaluate((e) => {
			const s = getComputedStyle(e, '::before');
			return { content: s.content, mask: s.maskImage || s.webkitMaskImage, width: s.width };
		});
		expect(plus.content, 'a drawn plus, no typed character').toBe('""');
		expect(plus.mask).toMatch(/^url\(/);
		expect(plus.width).not.toBe('0px');
	}
	await page.getByRole('button', { name: `More for ${title}`, exact: true }).click();
	await page.getByRole('menuitem', { name: 'Rename company…' }).click();
	await page.getByTestId('company-rename').fill('Renamed Films');
	await page.getByTestId('company-rename-save').click();
	await expect(page.getByRole('heading', { name: 'Renamed Films', level: 1 })).toBeVisible();
});

test('the Companies list is a table with its title, count and a search that can be emptied', async ({ page }) => {
	await signInAs(page, f.lead.email);
	await page.goto('/sales/companies');
	await hydrated(page);
	await expect(page.getByRole('heading', { name: 'Companies', level: 1 })).toBeVisible();
	for (const col of ['name', 'stage', 'people', 'reps']) await expect(head(page, col)).toBeVisible();
	await expect(tableRows(page).first()).toBeVisible();
	await expect(page.getByTestId('page-meta')).toContainText('companies');
	await page.getByTestId('company-search').fill('zzzz-nobody');
	await expect(tableRows(page)).toHaveCount(0);
	await expect(page.getByTestId('table-empty')).toContainText('No company matches that search.');
	await page.getByTestId('company-search').fill('');
	await expect(page.getByTestId('company-search')).toHaveValue('');
	await expect(tableRows(page).first()).toBeVisible();
});

test('a company has no owner: the table shows its stage and how many reps work it', async ({ page }) => {
	// 15 Dec: the server sends no owner for a company, to anyone.
	await signInAs(page, f.rep_a.email);
	const res = await page.request.get('/api/sales/companies');
	expect(res.ok(), await res.text()).toBeTruthy();
	// The studio's clients are listed too, with nobody from sales at them (no reps): a company
	// with people has its reps counted.
	const items = (await res.json()).items as { owner_name?: string | null; rep_count: number; people_count: number }[];
	expect(items.filter((c) => c.people_count > 0).length).toBeGreaterThan(0);
	for (const c of items) {
		expect(c.owner_name).toBeUndefined();
		if (c.people_count > 0) expect(c.rep_count).toBeGreaterThan(0);
	}
	await page.goto('/sales/companies');
	await hydrated(page);
	await expect(tableRows(page).first()).toBeVisible();
	await expect(head(page, 'name')).toBeVisible();
	await expect(head(page, 'reps')).toBeVisible();
	await expect(head(page, 'owner')).toHaveCount(0);
});

test('a rep does not find another rep\'s people', async ({ page }) => {
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people?q=Kavi');
	await hydrated(page);
	await expect(page.getByTestId('table-empty')).toBeVisible();
	await expect(tableRows(page)).toHaveCount(0);
	const theirs = f.people.find((p) => p.owner_id === f.rep_b.id)!;
	await page.goto(`/sales/people/${theirs.id}`);
	await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible();
});

test('a rep edits the job title in place and adds a note', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	// The details are plain fields in the Edit dialog (the brief's "Edit"), saved together. Under
	// 1366 px the person is one line until opened.
	await page.getByTestId('brief-person-fold').click();
	await page.getByTestId('person-edit').click();
	const edit = page.getByRole('dialog', { name: /^Edit / });
	await edit.getByTestId('edit-job-title').fill('Head of Marketing');
	await edit.getByTestId('edit-job-title').press('Enter');
	await expect(page.getByText('Details saved')).toBeVisible();
	await expect(edit).toHaveCount(0);
	// The page's line under the name says it.
	await expect(page.getByTestId('page-meta')).toContainText('Head of Marketing');
	await page.getByTestId('note-text').fill('Liked the mixer film.');
	await page.getByTestId('note-add').click();
	await expect(page.getByTestId('timeline').getByText('Liked the mixer film.')).toBeVisible();
});

test('opened directly in a new page, Back goes to Leads', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const back = page.getByTestId('back-link');
	await expect(back).toHaveText(/Back to Leads/);
	await back.click();
	await expect(page).toHaveURL(/\/sales\/people$/);
});

test('a rep sets a call back for tomorrow', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	// There is one place to set a status: the outcome form ("Log an outcome", no call).
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-Tomorrow').click();
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('timeline').locator('li').filter({ hasText: 'Answered' }).first()).toContainText('Call back');
	await expect(page.getByTestId('person-contact')).toBeVisible();
	await expect(page.getByTestId('next-step')).toContainText('Call back');
	// Without a date nothing is saved: Save and next is dimmed (aria-disabled, still pressable) and,
	// pressed, asks for it. On a lead with no plan: this one's call back tomorrow now fills the
	// date in (CRM feedback, 14 Dec: a status that needs a follow-up starts from the plan).
	const other = f.people.find((x) => x.owner_id === f.rep_a.id && x.id !== p.id)!;
	await page.goto(`/sales/people/${other.id}`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	await page.getByTestId('outcome-form').getByTestId('status-CB').click();
	const save = page.getByTestId('outcome-form').getByTestId('wrapup-save');
	await expect(save).toHaveAttribute('aria-disabled', 'true');
	await save.click({ force: true });
	await expect(page.getByText('Pick the next action’s day.')).toBeVisible();
});

test.describe('a rep in London', () => {
	test.use({ timezoneId: 'Europe/London' });

	test('a meeting typed at 15:00 is 15:00 on the rep’s clock, not India’s', async ({ page }) => {
		const p = mine();
		// The lead puts rep A's day in London.
		await signInAs(page, f.lead.email);
		const reps = (await (await page.request.get('/api/sales/reps')).json()) as { reps: { user_id: string; day: Record<string, unknown>; takes: unknown; away: unknown }[] };
		const a = reps.reps.find((r) => r.user_id === f.rep_a.id)!;
		const put = await page.request.put(`/api/sales/reps/${f.rep_a.id}/day`, {
			data: { day: { ...a.day, time_zone: 'Europe/London' }, takes: a.takes, away: a.away }
		});
		expect(put.ok(), await put.text()).toBeTruthy();

		await signInAs(page, f.rep_a.email);
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await page.getByTestId('log-outcome').click();
		const form = page.getByTestId('outcome-form');
		await form.getByTestId('status-MS').click();
		// The fixture lead has no email: Meeting scheduled needs one (23 Dec).
		await form.getByTestId('outcome-email-input').fill('client@example.test');
		await pickDate(form.getByRole('button', { name: /^Meeting day/ }), '2027-06-10');
		await pickOption(form.getByTestId('meeting-time'), '15:00');
		await form.getByTestId('wrapup-save').click();
		await expect(form).toHaveCount(0);
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await expect(page.getByTestId('timeline').locator('li').filter({ hasText: 'Answered' }).first()).toContainText('Meeting scheduled');
		const person = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { meeting_at: string };
		expect(Date.parse(person.meeting_at)).toBe(Date.parse('2027-06-10T14:00:00Z'));
	});
});

test('a rep adds a number, makes it main, removes the old one and corrects the time zone', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const numbers = page.getByRole('group', { name: 'Numbers' });
	const phonesOf = async () =>
		((await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { phones: { e164: string; is_main: boolean }[] }).phones;
	const before = (await phonesOf()).length;
	// The header shows the main number; "Add a number…" is in its menu (or a button when there is none).
	if (before === 0) await page.getByTestId('add-number').click();
	else {
		await numbers.getByTestId('phone-menu').first().click();
		await page.getByRole('menuitem', { name: 'Add a number…' }).click();
	}
	await page.getByTestId('add-number-raw').fill('+91 98765 00999');
	await page.getByTestId('add-number-save').click();
	await expect(page.getByText('Number added')).toBeVisible();
	// The others are one click away: "+N more numbers".
	const more = page.getByTestId('other-numbers');
	await expect(more).toContainText(`+${before} more number`);
	await more.click();
	const list = page.getByRole('dialog', { name: 'Other numbers' });
	const added = list.getByTestId('phone-menu').filter({ hasText: '+91 98765 00999' });
	await expect(added).toBeVisible();
	await expect(list.getByTestId('phone-menu')).toHaveCount(before);
	await added.click();
	await page.getByRole('menuitem', { name: 'Make main' }).click();
	await expect(page.getByText('Main number changed')).toBeVisible();
	const phones = await phonesOf();
	expect(phones.find((x) => x.is_main)?.e164).toBe('+919876500999');
	await expect(numbers.getByTestId('phone-menu').first()).toContainText('+91 98765 00999');
	// The old main number (now one of the others) is removed after a confirm.
	if (before > 0) {
		const others = page.getByRole('dialog', { name: 'Other numbers' });
		if (!(await others.isVisible())) await page.getByTestId('other-numbers').click();
		const old = others.getByTestId('phone-menu').first();
		await old.click();
		await page.getByRole('menuitem', { name: 'Remove the number…' }).click();
		await page.getByRole('button', { name: 'Remove' }).click();
		await expect(page.getByText('Number removed')).toBeVisible();
	}
	// The time zone is corrected in the Edit dialog, saved with Save details.
	await page.getByTestId('brief-person-fold').click();
	await page.getByTestId('person-edit').click();
	await pickOption(page.getByTestId('edit-time-zone'), 'Europe/London');
	await expect(page.getByTestId('edit-time-zone')).toContainText('Europe/London');
	await page.getByTestId('edit-save').click();
	await expect(page.getByText('Details saved')).toBeVisible();
	await page.getByTestId('person-edit').click();
	await expect(page.getByTestId('edit-time-zone')).toContainText('Europe/London');
});

test('the sales lead moves unassigned people to a rep, who then has them', async ({ page }) => {
	const free = f.people.filter((p) => p.owner_id === null);
	expect(free.length, 'the fixture has unassigned people').toBeGreaterThan(0);
	await signInAs(page, f.lead.email);
	await page.goto('/sales/people?unassigned=true');
	await hydrated(page);
	// The old link opens as the Owner filter (empty): only unassigned people.
	const rows = tableRows(page);
	await expect(rows.first()).toBeVisible();
	await expect(rows.first()).toContainText('Unassigned');
	const names: string[] = [];
	for (const p of free.slice(0, 2)) {
		await rows.filter({ hasText: p.name }).getByTestId('pick-row').check();
		names.push(p.name);
	}
	await page.getByTestId('bulk-owner').click();
	await pickOption(page.locator('#bulk-value-owner'), 'Ravi Rep');
	await page.getByTestId('bulk-apply').click();
	await page.getByRole('dialog').getByRole('button', { name: 'Change' }).click();
	await expect(page.getByText(/Rep changed for \d+ leads?/)).toBeVisible();

	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	for (const name of names) await expect(tableRows(page).filter({ hasText: name })).toBeVisible();
});

test('the phone menu opens with the keyboard and Copy number copies the number', async ({ page, context }) => {
	const p = mine();
	await context.grantPermissions(['clipboard-read', 'clipboard-write']);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const trigger = page.getByTestId('phone-menu').first();
	await trigger.focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('menuitem', { name: 'Copy number' })).toBeVisible();
	await page.getByRole('menuitem', { name: 'Copy number' }).click();
	expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(p.phone);
});

test('the company page lists the colleagues and adds one', async ({ page }) => {
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/companies/${p.company_id}`);
	await hydrated(page);
	await expect(page.getByTestId('company-people').getByRole('link')).toHaveCount(4);
	await page.getByTestId('add-colleague').click();
	await page.getByTestId('new-name').fill('Another KDM');
	await page.getByTestId('new-phone').fill('98765 43210');
	await page.getByTestId('new-save').click();
	await expect(page.getByRole('heading', { name: 'Another KDM', level: 1 })).toBeVisible();
});

test('at phone width each status sits beside its own person', async ({ page }) => {
	// QA I7: the status chip was a full-width bar under the name, nearer the next person.
	await page.setViewportSize({ width: 390, height: 844 });
	const p = mine();
	await signInAs(page, f.rep_a.email);
	await page.goto(`/companies/${p.company_id}`);
	await hydrated(page);
	const rows = page.getByTestId('colleague-row');
	await expect(rows).toHaveCount(4);
	for (let i = 0; i < 4; i++) {
		const row = rows.nth(i);
		const name = (await row.getByRole('link').boundingBox())!;
		const chip = (await row.locator('.ui-pill').boundingBox())!;
		// On the name's line, to its right, and only as wide as its word.
		expect(chip.y, `row ${i}`).toBeLessThan(name.y + name.height);
		expect(chip.y + chip.height, `row ${i}`).toBeGreaterThan(name.y);
		expect(chip.x, `row ${i}`).toBeGreaterThanOrEqual(name.x + name.width);
		expect(chip.width, `row ${i}`).toBeLessThan(200);
	}
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('adding someone who is another rep\'s says only that the number is with the sales team', async ({ page }) => {
	const theirs = f.people.find((p) => p.owner_id === f.rep_b.id)!;
	await signInAs(page, f.rep_a.email);
	await page.goto('/sales/people');
	await hydrated(page);
	await page.getByTestId('add-person').click();
	await page.getByTestId('new-name').fill('Someone New');
	await page.getByTestId('new-phone').fill(theirs.phone);
	await page.getByTestId('new-save').click();
	// UX 9.2: the duplicate is the number, not the company.
	await expect(page.getByText('This number or email is already with the sales team. Ask the sales manager.')).toBeVisible();
	await expect(page.getByTestId('open-existing')).toHaveCount(0);
});

for (const width of [1280, 390]) {
	test(`the person page has no sideways scroll and no accessibility violations at ${width}px`, async ({ page }) => {
		const p = mine();
		await page.setViewportSize({ width, height: 900 });
		await signInAs(page, f.rep_a.email);
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
		expect(overflow).toBe(false);
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => v.id)).toEqual([]);
	});

	test(`the People list has no accessibility violations at ${width}px`, async ({ page }) => {
		await page.setViewportSize({ width, height: 900 });
		await signInAs(page, f.rep_a.email);
		await page.goto('/sales/people');
		await hydrated(page);
		const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => v.id)).toEqual([]);
	});
}
