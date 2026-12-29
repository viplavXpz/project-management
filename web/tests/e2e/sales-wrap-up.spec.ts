/**
 * Sales redesign, Part 3: the outcome form on the lead page (it replaced the floating wrap-up card).
 * "Call from my phone" (the page's Call button) opens the form with focus in it; No answer saves
 * No response and attempt 1; a connected call saves CB tomorrow with a remark; Later today is a chip; keys
 * 1 to 6, T, L and Ctrl+Enter work while the form has focus; Escape is ignored while the outcome
 * is unsaved; a call from the rep's phone survives a reload; an outcome can also be logged by hand.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { goTo } from './nav';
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

const mineAt = (n: number) => f.people.filter((p) => p.owner_id === f.rep_a.id)[n];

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

async function callFromPhone(page: Page) {
	// The page's main button: "Call from my phone" where browser calling is not available.
	await page.getByTestId('call-main').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
}

/** "Save and next" moves on to the next person on the rep's list (design §7.1): come back to
 *  the person the call was with. */
async function saveAndBack(page: Page, personId: string) {
	await page.getByTestId('outcome-form').getByTestId('wrapup-save').click();
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	await page.goto(`/sales/people/${personId}`);
	await hydrated(page);
}

test('no answer: the person shows No response and attempt 1', async ({ page }) => {
	const p = mineAt(0);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-no-answer').click();
	await saveAndBack(page, p.id);
	// Activity says it in its own words: "No answer · try 1 of N" (the status moves to No response).
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'No answer' }).filter({ hasText: 'try 1' })).toBeVisible();
	await expect(page.getByTestId('next-step')).toBeVisible();
});

test('connected: CB tomorrow with a remark lands on the timeline', async ({ page }) => {
	const p = mineAt(1);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-Tomorrow').click();
	await form.getByTestId('wrapup-remark').fill('Liked the mixer film.');
	await saveAndBack(page, p.id);
	// "Answered · Call back", with the remark under it.
	const answered = page.getByTestId('timeline-entry').filter({ hasText: 'Liked the mixer film' });
	await expect(answered).toBeVisible();
	await expect(answered).toContainText('Call back');
	await expect(page.getByTestId('next-step')).toContainText('Call back');
});

test('connected: the Later today chip saves a call-back with a time and moves on', async ({ page }) => {
	const p = mineAt(2);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('wrapup-remark').fill('In a meeting, call later.');
	// The chip: the server sets CB a few hours on.
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-Later today').click();
	await expect(form.getByTestId('chip-Later today')).toHaveAttribute('aria-pressed', 'true');
	await form.getByTestId('wrapup-save').click();
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	const answered = page.getByTestId('timeline-entry').filter({ hasText: 'In a meeting, call later' });
	await expect(answered).toBeVisible();
	await expect(answered).toContainText('Call back');
	await expect(page.getByTestId('next-step')).toContainText('Call back');
});

test('keys: 1 picks a quick status, T is tomorrow, L is later today', async ({ page }) => {
	const p = mineAt(3);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const form = page.getByTestId('outcome-form');
	// Focus is in the form after a call: the keys work without a click.
	await page.keyboard.press('1');
	await expect(form.locator('.status[aria-pressed="true"]')).toHaveCount(1);
	await page.keyboard.press('t');
	await expect(form.getByTestId('chip-Tomorrow')).toHaveAttribute('aria-pressed', 'true');
	await page.keyboard.press('l');
	await expect(form.getByTestId('chip-Later today')).toHaveAttribute('aria-pressed', 'true');
	// Typed into the remark, they are only letters.
	await form.getByTestId('wrapup-remark').fill('');
	await form.getByTestId('wrapup-remark').press('t');
	await expect(form.getByTestId('wrapup-remark')).toHaveValue('t');
});

test('Escape is ignored while the outcome is unsaved, and a call to someone else waits', async ({ page }) => {
	const first = mineAt(0);
	const second = mineAt(2);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${first.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	// Another person's call cannot start until this one is saved. The rep moves on in the app (a
	// colleague at the same company); Today says the outcome is waiting.
	await page.getByTestId('brief-company-fold').click();
	await page.getByTestId('colleague-row').getByRole('link', { name: second.name, exact: true }).click();
	await expect(page.getByRole('heading', { name: second.name, level: 1 })).toBeVisible();
	await expect(page.getByTestId('call-main')).toHaveAttribute('aria-disabled', 'true');
	// In the app, not a reload: a reload takes the rep back to the lead (the next test).
	await goTo(page, 'Today');
	await expect(page).toHaveURL(/\/sales\/today$/);
	await expect(page.getByTestId('outcome-waiting')).toBeVisible();
	await page.getByTestId('open-outcome').click();
	await expect(page.getByTestId('outcome-form')).toBeVisible();
});

test('Escape in the date picker closes the picker only; the form keeps what was chosen', async ({ page }) => {
	const p = mineAt(4);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-connected').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('wrapup-remark').fill('Call after the trade fair.');
	await form.getByRole('button', { name: /^Next action day/ }).click();
	await expect(page.locator('.ui-cal')).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.locator('.ui-cal')).toHaveCount(0);
	await expect(form).toBeVisible();
	await expect(form.getByTestId('wrapup-remark')).toHaveValue('Call after the trade fair.');
	await expect(form.getByTestId('status-CB')).toHaveAttribute('aria-pressed', 'true');
});

test('a call from my phone survives a reload until it is saved', async ({ page }) => {
	const p = mineAt(1);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	// UX 5.3: a typed address elsewhere stays where it is and says an outcome waits, with the way to
	// it (only a reload of the tab the call began in goes back to the lead by itself).
	await page.goto('/sales/companies');
	await hydrated(page);
	await expect(page).toHaveURL(/\/sales\/companies$/);
	await expect(page.getByTestId('wrapup-banner')).toContainText(`Your call to ${p.name} is not logged yet.`);
	await page.goto('/sales/today');
	await hydrated(page);
	await expect(page).toHaveURL(/\/sales\/today$/);
	await page.getByTestId('open-outcome').click();
	// In the calling queue, as Open first lead (round 4, 3.3).
	await expect(page).toHaveURL(new RegExp(`/sales/people/${p.id}\\?queue=today$`));
	await expect(page.getByTestId('outcome-form')).toBeVisible();
	await page.getByTestId('toggle-no-answer').click();
	// Save and next goes on to another of Today's leads, still in the queue (round 5, 8.13 / tc #5:
	// only the address of Open the outcome was checked, so a Save and next that went nowhere passed).
	const today = (await (await page.request.get('/api/sales/today')).json()) as {
		sections: { items: { person_id: string; name: string; worked?: boolean | null }[] }[];
	};
	const others = today.sections.flatMap((s) => s.items).filter((i) => i.person_id !== p.id && !i.worked);
	expect(others.length, 'Today has another lead to go on to').toBeGreaterThan(0);
	const save = page.getByTestId('wrapup-save');
	await expect(save).toContainText('Save and next');
	await save.click();
	await expect(page).not.toHaveURL(new RegExp(`/sales/people/${p.id}`));
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?queue=today$/);
	const landed = /\/sales\/people\/([0-9a-f-]+)\?/.exec(page.url())![1];
	const next = others.find((i) => i.person_id === landed);
	expect(next, `the lead Save and next opened (${landed}) is one of Today's`).toBeTruthy();
	await expect(page.getByRole('heading', { level: 1, name: next!.name })).toBeVisible();
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	// Saved: a reload brings nothing back.
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
});

test('a call back from the no answer form keeps a lead nobody has reached at No response, with the day', async ({ page }) => {
	const p = mineAt(3);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.getByTestId('toggle-no-answer').click();
	await page.getByTestId('call-back-on').click();
	await page.getByTestId('callback').getByRole('button', { name: 'Tomorrow' }).click();
	await saveAndBack(page, p.id);
	// The miss is try 1: nobody had reached the lead before the call, so it counts (B1, the owner,
	// 24 Dec), and the lead stays at No response with the day the rep picked (B9, 25 Dec).
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'No answer' }).filter({ hasText: 'try 1' })).toBeVisible();
	await expect(page.getByTestId('next-step')).toContainText(/Try 2 of \d+, due /);
	const saved = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { status: string; follow_up_on: string | null };
	expect(saved.status).toBe('NR');
	expect(saved.follow_up_on).not.toBeNull();
});

test('the line above Save says whether the next action is kept or cleared, and Save does it', async ({ page }) => {
	const p = mineAt(2);
	await signInAs(page, f.rep_a.email);
	const day = new Date(Date.now() + 7 * 86_400_000).toISOString().slice(0, 10);
	const set = await page.request.post(`/api/sales/people/${p.id}/status`, { data: { code: 'CB', follow_up_on: day } });
	expect(set.ok(), await set.text()).toBeTruthy();
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	const line = form.getByTestId('keep-next-action');
	await form.getByTestId('status-CB').click();
	await expect(line).toHaveCount(0);
	// Call back given up for Find other KDM: cleared unless the rep keeps it.
	await form.getByTestId('status-FOK').click();
	await expect(line).toContainText(/Next action .+ \(call\) will be cleared/);
	await line.getByRole('button', { name: 'Keep it instead' }).click();
	await expect(line).toContainText('will be kept');
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	const saved = (await (await page.request.get(`/api/sales/people/${p.id}`)).json()) as { status: string; follow_up_on: string | null };
	expect(saved).toMatchObject({ status: 'FOK', follow_up_on: day });
});

test('an outcome can be logged by hand, without a call', async ({ page }) => {
	const p = mineAt(2);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await expect(form).toBeVisible();
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-remark').fill('Wrote back by email.');
	await page.keyboard.press('Control+Enter');
	await expect(form).toHaveCount(0);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	// By hand, so it is a status entry (its words, minus the full stop) rather than a call.
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'Wrote back by email' })).toBeVisible();
});

test('the form has no accessibility violations at desktop and phone width', async ({ page }) => {
	const p = mineAt(0);
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	for (const width of [1280, 390]) {
		await page.setViewportSize({ width, height: 900 });
		await page.goto(`/sales/people/${p.id}`);
		await hydrated(page);
		await callFromPhone(page);
		// At phone width the form is a sheet that fades in: check it once it is drawn, not half-faded.
		await page.evaluate(() => Promise.allSettled(document.getAnimations().map((a) => a.finished)));
		const axe =await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
		expect(axe.violations.map((v) => v.id), `${width}px`).toEqual([]);
		// Save it, so the next width starts clean.
		await page.getByTestId('toggle-no-answer').click();
		// Wait for the save itself: the form closes before the answer comes, and opening the lead
		// again at once (at the phone's width) could cut the save short or meet the page's own move
		// to the next person.
		const saved = page.waitForResponse((r) => r.request().method() === 'POST' && /\/wrap-up$/.test(new URL(r.url()).pathname));
		await page.getByTestId('wrapup-save').click();
		expect((await saved).ok(), 'the call is saved').toBe(true);
		await expect(page.getByTestId('outcome-form')).toHaveCount(0);
	}
});

test('round 7 (6.2): the "not logged yet" banner keeps quiet where the page says it, and under a dialog or sheet', async ({ page }) => {
	const p = mineAt(1);
	const other = mineAt(2);
	await page.setViewportSize({ width: 1366, height: 768 });
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	// Another lead's page says it beside Call ("Wrap up the last call first · Open …"): said once.
	await page.goto(`/sales/people/${other.id}`);
	await hydrated(page);
	await expect(page.getByTestId('call-reason')).toHaveText(/^Wrap up the last call first/);
	await expect(page.getByTestId('wrapup-banner')).toHaveCount(0);
	// Elsewhere the banner says it.
	await page.goto('/sales/companies');
	await hydrated(page);
	const banner = page.getByTestId('wrapup-banner');
	await expect(banner).toBeVisible();
	// A phone: never over a sheet (Find's, here); back once it closes.
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(banner).toBeVisible();
	await page.getByTestId('strip-find').click();
	await expect(page.getByRole('dialog')).toBeVisible();
	await expect(banner).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(banner).toBeVisible();
});

test('round 7 (6.3): on a phone the bulk bar takes the banner into its top row as a "Log call" chip', async ({ page }) => {
	const p = mineAt(1);
	await page.setViewportSize({ width: 390, height: 844 });
	await noDialler(page);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await callFromPhone(page);
	await page.goto('/sales/people');
	await hydrated(page);
	const banner = page.getByTestId('wrapup-banner');
	await expect(banner).toBeVisible();
	await page.getByTestId('phone-select').click();
	await page.getByTestId('pick-row').nth(0).check();
	await page.getByTestId('pick-row').nth(1).check();
	const bar = page.getByTestId('bulk-bar');
	await expect(bar.getByTestId('bulk-count')).toHaveText('2 selected');
	await expect(banner).toHaveCount(0);
	const chip = bar.getByTestId('wrapup-chip');
	await expect(chip).toHaveText('Log call');
	await expect(chip).toHaveAttribute('href', `/sales/people/${p.id}`);
	await expect(chip).toHaveAccessibleName(`Log call to ${p.name}: not logged yet`);
	// On the count's line, not a row of its own; the bar stands on the bottom menu, with no banner
	// between them.
	const count = (await bar.getByTestId('bulk-count').boundingBox())!;
	const c = (await chip.boundingBox())!;
	expect(Math.abs(c.y + c.height / 2 - (count.y + count.height / 2))).toBeLessThan(4);
	expect(c.x + c.width).toBeLessThanOrEqual((await bar.boundingBox())!.x + (await bar.boundingBox())!.width);
	const barBox = (await bar.boundingBox())!;
	const menu = (await page.locator('nav[data-bottom-bar]').boundingBox())!;
	expect(menu.y - (barBox.y + barBox.height)).toBeLessThan(24);
	// The selection cleared: the banner is back.
	await bar.getByTestId('bulk-clear').click();
	await expect(bar).toHaveCount(0);
	await expect(banner).toBeVisible();
});

test('the email reminder never floats: a pill in the sidebar, on a lead page too', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 720 });
	await signInAs(page, f.rep_a.email);
	// A call-back with no email (the fixture's leads have none): the list has one lead.
	const tomorrow = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata' }).format(new Date(Date.now() + 2 * 86_400_000));
	const set = await page.request.post(`/api/sales/people/${mineAt(0).id}/status`, { data: { code: 'CB', follow_up_on: tomorrow } });
	expect(set.ok(), await set.text()).toBeTruthy();
	for (const path of ['/sales/people', `/sales/people/${mineAt(0).id}`]) {
		await page.goto(path);
		await hydrated(page);
		const pill = page.locator('aside[data-sidebar]').getByTestId('needs-email-pill');
		await expect(pill).toHaveAccessibleName('1 needs an email');
		await expect(page.getByTestId('needs-email')).toHaveCount(0);
		await pill.click();
		await expect(page.getByRole('dialog', { name: '1 lead needs an email' })).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(page.getByRole('dialog')).toHaveCount(0);
	}
});

test('a note saved with an outcome shows Saved, and is still there after a reload and in a new page', async ({ page, context }) => {
	const p = mineAt(2);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-remark').fill('Asked for the price list.');
	const notes: string[] = [];
	page.on('request', (r) => {
		if (r.method() === 'POST' && r.url().endsWith('/notes')) notes.push(r.url());
	});
	await form.getByTestId('wrapup-save').click();
	await expect(form).toHaveCount(0);
	const entry = (on: typeof page) => on.getByTestId('timeline-entry').filter({ hasText: 'Asked for the price list.' });
	await expect(entry(page)).toBeVisible();
	await expect(entry(page).getByTestId('entry-saved')).toBeVisible();
	expect(notes, 'the outcome and its note go in one request').toEqual([]);
	await page.reload();
	await hydrated(page);
	await expect(entry(page)).toBeVisible();
	await expect(page.getByTestId('entry-saved')).toHaveCount(0);
	const other = await context.newPage();
	await other.goto(`/sales/people/${p.id}`);
	await hydrated(other);
	await expect(entry(other)).toBeVisible();
});

test('a restored note draft says Not saved yet and is not in Activity', async ({ page }) => {
	const p = mineAt(1);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}`);
	await hydrated(page);
	await page.getByTestId('note-text').fill('Typed and never sent.');
	await expect(page.getByTestId('note-unsaved')).toHaveCount(0);
	page.once('dialog', (d) => void d.accept());
	await page.reload();
	await hydrated(page);
	await expect(page.getByTestId('note-unsaved')).toContainText('Not saved yet');
	await expect(page.getByTestId('note-text')).toHaveValue('Typed and never sent.');
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'Typed and never sent.' })).toHaveCount(0);
	await page.getByTestId('note-unsaved-discard').click();
	await expect(page.getByTestId('note-unsaved')).toHaveCount(0);
	await expect(page.getByTestId('note-text')).toHaveValue('');
	await page.getByTestId('note-text').fill('Saved from the draft line.');
	page.once('dialog', (d) => void d.accept());
	await page.reload();
	await hydrated(page);
	await page.getByTestId('note-unsaved-save').click();
	await expect(page.getByTestId('timeline-entry').filter({ hasText: 'Saved from the draft line.' })).toBeVisible();
	await expect(page.getByTestId('note-unsaved')).toHaveCount(0);
});

test('a typed outcome note survives a reload, goes once saved, and never follows to the next lead', async ({ page }) => {
	const p = mineAt(1);
	const key = `xp:composer-draft:outcome:${p.id}`;
	const kept = () => page.evaluate((k) => sessionStorage.getItem(k), key);
	await signInAs(page, f.rep_a.email);
	await page.goto(`/sales/people/${p.id}?queue=today`);
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	const form = page.getByTestId('outcome-form');
	await form.getByTestId('wrapup-remark').fill('Wants a sample film first.');
	await expect(form.getByTestId('outcome-note-unsaved')).toHaveCount(0);
	// The page asks before a reload loses a half-logged outcome.
	page.once('dialog', (d) => void d.accept());
	await page.reload();
	await hydrated(page);
	await page.getByTestId('log-outcome').click();
	await expect(form.getByTestId('wrapup-remark')).toHaveValue('Wants a sample film first.');
	await expect(form.getByTestId('outcome-note-unsaved')).toHaveText('Not saved yet: press Save and next');
	await form.getByTestId('status-CB').click();
	await form.getByTestId('chip-3 days').click();
	await form.getByTestId('wrapup-save').click();
	await expect(page).not.toHaveURL(new RegExp(`/sales/people/${p.id}`));
	await expect(page).toHaveURL(/\/sales\/people\/[0-9a-f-]+\?queue=today$/);
	expect(await kept()).toBeNull();
	await page.getByTestId('log-outcome').click();
	await expect(form.getByTestId('wrapup-remark')).toHaveValue('');
	await expect(form.getByTestId('outcome-note-unsaved')).toHaveCount(0);
});
