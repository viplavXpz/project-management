/**
 * The redesign's studio pages (W3): home, "Client said…" with a pasted message, assigning from the
 * home, the plan table, dates in the rows, Undo, and the click counts the review asked for.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { reviewFixture, seed as reseed, signInAs } from './review-helpers';
import { chooseFrom, openMilestone, openSaid, recordSaid, rowOf, said } from './studio-helpers';
import { pickDate, pickOption } from './controls';

test.use({ baseURL: WEB });

interface Seed {
	lead_email: string;
	artist_email: string;
	client_email: string;
	project_visible: string;
}
let seed: Seed;
test.beforeEach(async ({ request }) => {
	seed = (await reseed(request)) as Seed;
});

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

/** Counts presses (clicks and ticks) from now on, as the reviewer did; typing is not a press. */
async function countClicks(page: Page): Promise<() => Promise<number>> {
	await page.exposeFunction('pressed', () => void (n += 1));
	let n = 0;
	const hook = () => document.addEventListener('pointerdown', () => void (window as unknown as { pressed: () => void }).pressed(), true);
	await page.addInitScript(hook);
	await page.evaluate(hook);
	return async () => n;
}
const toast = (page: Page, text: string | RegExp) => page.getByTestId('toast').filter({ hasText: text });
const PASTED = 'Hi Lena, loved it overall!\n- Make the cap darker\n- Logo bigger on the last frame\n- Can the music start earlier?\nThanks';

async function paste(page: Page, text: string) {
	await said(page).getByTestId('said-paste').focus();
	await page.evaluate((t) => {
		const data = new DataTransfer();
		data.setData('text', t);
		document.activeElement!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
	}, text);
}

test('three_comments_from_whatsapp_then_assigned_both_from_the_home @ci', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	await open(page, '/');
	const clicks = await countClicks(page);

	const row = page.getByTestId('waiting').getByTestId('thing').filter({ hasText: 'review Review fixture' });
	// "Copy message" waits in the row's "⋯" menu: reached, opened and chosen with the keyboard alone.
	await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
	await row.getByRole('button', { name: /^More for/ }).focus();
	await page.keyboard.press('Enter');
	// The menu holds "Record the client's answer" first, then "Copy message": both by keyboard.
	await expect(page.getByRole('menuitem', { name: "Record the client's answer" })).toBeFocused();
	await page.keyboard.press('ArrowDown');
	await expect(page.getByRole('menuitem', { name: 'Copy message' })).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(toast(page, 'Message copied')).toBeVisible();
	// Recording the client's answer is in the row's "..." too, never a button on every row.
	await expect(row.getByRole('button', { name: /^Record the client's answer/ })).toHaveCount(0);
	await row.getByRole('button', { name: /^More for/ }).click();
	await page.getByRole('menuitem', { name: "Record the client's answer" }).click();
	const dialog = said(page);
	// The pressed row first, the rest behind one button.
	await expect(dialog.getByRole('checkbox', { name: /^Approved Review fixture/ })).toBeVisible();
	await expect(dialog.getByRole('checkbox', { name: /plan/ })).toHaveCount(0);
	await dialog.getByRole('checkbox', { name: /^Changes to Review fixture/ }).click();
	await paste(page, PASTED);
	// Each line is offered; the greeting and the thanks start unticked and say why.
	const lines = dialog.getByTestId('said-line');
	await expect(lines).toHaveCount(5);
	await expect(lines.first()).toContainText('Not a comment');
	await expect(lines.first().getByRole('checkbox')).not.toBeChecked();
	await expect(dialog.getByTestId('said-round')).toHaveText('This becomes round 1 of 3.');
	await dialog.getByRole('radio', { name: 'WhatsApp' }).click();
	await expect(dialog.getByTestId('said-record')).toHaveText('Record 3 comments');
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeHidden();
	await expect(toast(page, 'Recorded as round 1.')).toBeVisible();
	expect(await clicks(), 'record 3 comments from WhatsApp: the menu and its item are one press more than the old button').toBe(5);

	// Feedback is in: the home offers to assign it, and the milestone's people are asked once.
	const needs = page.getByTestId('needs-you').getByTestId('thing').filter({ hasText: '3 comments on Review fixture' });
	await needs.getByRole('button', { name: /^Assign 3 comments/ }).click();
	const assign = page.getByRole('dialog', { name: 'Assign 3 comments' });
	await expect(assign.getByTestId('assign-row')).toHaveCount(3);
	await expect(assign).toContainText('Make the cap darker');
	await pickOption(assign.getByLabel('Give them to'), /^(?!Choose a person)/);
	await assign.getByTestId('give-all').click();
	await expect(toast(page, /3 comments given to/)).toBeVisible();
	await expect(needs).toHaveCount(0);
	// Undo brings the row back.
	await toast(page, /3 comments given to/).getByRole('button', { name: 'Undo' }).click();
	await expect(needs).toBeVisible();
});

test('assigning_to_the_milestones_artist_is_two_presses', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	await signInAs(page, f.lead.email);
	const put = await page.request.put(`/api/projects/${f.project_id}/milestones/${f.milestone_id}/assignees`, {
		data: { user_ids: [f.artists[0].user_id] }
	});
	expect(put.status()).toBe(204);
	await open(page, '/');
	const clicks = await countClicks(page);
	await page.getByTestId('needs-you').getByRole('button', { name: /^Assign \d+ comment/ }).click();
	await page.getByTestId('give-all').click();
	await expect(toast(page, /given to/)).toBeVisible();
	expect(await clicks()).toBe(2);
});

test('a_refused_recording_leaves_no_half_written_comments', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	const dialog = await openSaid(page);
	await dialog.getByRole('checkbox', { name: /^Changes to/ }).check();
	await paste(page, 'Darker cap\nCrop the top');
	await dialog.getByRole('radio', { name: 'Call' }).check();
	await page.route('**/api/projects/*/record', (route) => route.fulfill({ status: 422, json: { error: 'agreed_before_project' } }));
	await dialog.getByTestId('said-record').click();
	await expect(dialog.getByRole('alert')).toBeVisible();
	await page.unroute('**/api/projects/*/record');
	// Changed meanwhile: the old lines go, the new ones are recorded, once.
	await dialog.getByRole('textbox', { name: 'Comment 2' }).fill('Crop the top a little');
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeHidden();
	const { comments } = await (await page.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`)).json();
	expect(comments.map((c: { body: string }) => c.body).sort()).toEqual(['Crop the top a little', 'Darker cap']);
});

test('recording_an_approval_names_the_unsent_comments_of_the_client @ci', async ({ page, request }) => {
	const f = await reviewFixture(request, { state: 'drafts', kind: 'image' });
	await signInAs(page, f.lead.email);
	await open(page, `/projects/${f.project_id}`);
	const dialog = await openSaid(page);
	await dialog.getByRole('checkbox', { name: /^Approved/ }).check();
	await expect(dialog.getByTestId('not-sent').first()).toContainText(/\d+ unsent comments? by .+ will not be sent\./);
	// Names and counts, never the words.
	const drafts = await (async () => {
		const p = await page.context().browser()!.newPage({ baseURL: WEB });
		await signInAs(p, f.client_lead!.email);
		const r = await (await p.request.get(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`)).json();
		await p.close();
		return (r.comments as { body: string }[]).map((c) => c.body);
	})();
	expect(drafts.length).toBeGreaterThan(0);
	for (const body of drafts) await expect(dialog).not.toContainText(body);
	await recordSaid(dialog, [], 'Call');
	await expect(page.getByRole('button', { name: 'Show 1 finished' })).toBeVisible();
});

test('new_project_to_plan_sent_takes_four_presses', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, '/');
	const clicks = await countClicks(page);
	await page.getByRole('link', { name: 'New project' }).click();
	await page.getByLabel('Client', { exact: true }).fill('Acme Foods');
	await page.getByLabel('Project name').fill('Bottle film');
	const beforeDate = await clicks();
	await pickDate(page.getByLabel('Delivery date'), '2030-03-29');
	const datePresses = (await clicks()) - beforeDate;
	await page.getByLabel(/Client person/).fill('Maya Shah');
	await page.getByLabel(/Their email/).fill('maya@acme.example');
	await page.getByRole('button', { name: 'Create' }).click();
	await page.getByRole('button', { name: 'Send plan' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Send plan' }).click();
	await expect(page.getByTestId('plan-status')).toContainText('waiting for Acme Foods to confirm');
	expect((await clicks()) - datePresses).toBe(4);
	// The invitation goes with the plan: the one message names the project.
	await expect(toast(page, 'the invitation went to them with the plan in it')).toBeVisible();
	const mail = await (await page.request.get(`${API}/api/test/last-email`, { params: { to: 'maya@acme.example' } })).json();
	expect(`${mail.subject} ${mail.text}`).toContain('Bottle film');
});

test('the_plan_table_saves_several_rows_at_once_and_names_a_refused_one', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	await page.getByRole('button', { name: 'Edit the plan' }).click();
	const table = page.getByTestId('plan-table');
	await table.getByLabel('Name of Modelling').fill('Model');
	await pickDate(table.getByLabel('Layout review ends'), '2030-03-08');
	await table.getByRole('button', { name: 'Save plan' }).click();
	// The start lies after the end: the row is named and nothing is saved.
	await expect(table.getByRole('alert')).toContainText('Layout review:');
	expect((await (await page.request.get(`/api/projects/${seed.project_visible}/milestones`)).json())[0].name).toBe('Modelling');

	await pickDate(table.getByLabel('Layout review ends'), '2030-03-13');
	await pickOption(table.getByLabel('Give all to'), 'Arjun');
	await table.getByRole('button', { name: 'Add milestone' }).click();
	await page.keyboard.type('Colour');
	const [put] = await Promise.all([
		page.waitForRequest((r) => r.url().endsWith('/plan/table')),
		table.getByRole('button', { name: 'Save plan' }).click()
	]);
	expect(put.method()).toBe('PUT');
	await expect(toast(page, 'Plan saved.')).toBeVisible();
	await expect(page.getByTestId('milestone')).toHaveCount(4);
	await expect(page.getByTestId('milestone').nth(2)).toContainText('Colour');
	await expect(rowOf(page, 'Model')).toContainText('Arjun');
	await expect(rowOf(page, 'Layout review')).toContainText('13 Mar 2030');

	// Leaving with changes asks; a sent plan warns before it goes back to draft.
	expect((await page.request.post(`/api/projects/${seed.project_visible}/plan/send`)).ok()).toBeTruthy();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
	await page.getByRole('button', { name: 'Edit the plan' }).click();
	await table.getByLabel('Name of Layout review').fill('Layout');
	await page.getByRole('link', { name: 'History' }).click();
	await page.getByRole('button', { name: 'Keep editing' }).click();
	await table.getByRole('button', { name: 'Save plan' }).click();
	await expect(page.getByRole('dialog')).toContainText('Change the plan sent to the client?');
	await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
	await table.getByRole('button', { name: 'Cancel' }).click();
	await page.getByRole('button', { name: 'Close without saving' }).click();
	await expect(rowOf(page, 'Layout review')).toBeVisible();
	await expect(page.getByTestId('plan-status')).toContainText('Sent');
});

test('the_project_head_stays_put_on_every_tab_and_people_opens_in_place', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const base = `/projects/${seed.project_visible}`;
	await open(page, base);
	const where = async () => ({
		title: await page.locator('h1').innerText(),
		tabs: (await page.locator('.project-tabs').boundingBox())!.y,
		buttons: (await page.locator('header.ph .side').boundingBox())!.x
	});
	const overview = await where();
	for (const tab of ['versions', 'files', 'history']) {
		await page.getByTestId(`project-tab-${tab}`).click();
		await page.waitForURL(new RegExp(`/${tab}$`));
		await expect(page.getByTestId(`project-tab-${tab}`)).toHaveAttribute('aria-current', 'page');
		// The same name, the tabs at the same height and the buttons at the same place: nothing moves.
		expect(await where(), tab).toEqual(overview);
	}
	// "People" is a panel over the page the person is on, never a jump to the overview.
	await page.getByTestId('project-tab-people').click();
	await expect(page.getByTestId('side-panel').getByRole('heading', { name: 'People', exact: true })).toBeVisible();
	expect(new URL(page.url()).pathname).toBe(`${base}/history`);
	await page.keyboard.press('Escape');
	await expect(page.getByTestId('side-panel')).toBeHidden();
	// The head has no People button any more (the tab is the one way); a link to the panel opens it on this page.
	await expect(page.getByRole('button', { name: /^People/ })).toHaveCount(0);
	await open(page, `${base}/versions?open=people`);
	await expect(page.getByTestId('side-panel').getByRole('heading', { name: 'People', exact: true })).toBeVisible();
	await page.keyboard.press('Escape');
	// "Client said…" opens here too; the rare things in "..." open on the overview.
	await expect(await openSaid(page)).toContainText('Alpha');
	await page.keyboard.press('Escape');
	await chooseFrom(page, 'Alpha', 'Project details');
	await expect(page.getByTestId('side-panel').getByRole('heading', { name: 'Project details', exact: true })).toBeVisible();
	expect(new URL(page.url()).pathname).toBe(base);
});

test('a_later_end_in_the_plan_table_asks_the_client_like_the_row_does', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	// The plan is confirmed: Layout review is agreed for 14 Mar 2030.
	expect((await page.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: seed.project_visible, state: 'sent' } })).ok()).toBeTruthy();
	await open(page, `/projects/${seed.project_visible}`);
	await recordSaid(await openSaid(page), [/^Yes to the plan/], 'Call');
	await page.getByRole('button', { name: 'Edit the plan' }).click();
	const table = page.getByTestId('plan-table');
	// A day after the agreed one can be chosen: it becomes the question to the client, and the
	// row keeps its date until they answer.
	await pickDate(table.getByLabel('Layout review ends'), '2030-03-18');
	const ask = page.getByRole('dialog', { name: 'New date for Layout review' });
	await expect(ask).toContainText('Agreed now: Thu 14 Mar 2030');
	await expect(ask).toContainText('18 Mar 2030');
	await ask.getByRole('button', { name: 'Cancel' }).click();
	await expect(table.getByLabel('Layout review ends')).toContainText('14 Mar 2030');
	// An earlier day is the studio's own to change.
	await pickDate(table.getByLabel('Layout review ends'), '2030-03-12');
	await expect(table.getByLabel('Layout review ends')).toContainText('12 Mar 2030');
});

test('old_addresses_open_the_right_thing', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	const list = await (await page.request.get(`/api/projects/${seed.project_visible}/milestones`)).json();
	const layout = list.find((m: { name: string }) => m.name === 'Layout review');
	await open(page, `/projects/${seed.project_visible}#milestone-${layout.id}`);
	await expect(page.getByTestId('side-panel').getByRole('heading', { name: 'Layout review' })).toBeVisible();
	await open(page, `/projects/${seed.project_visible}#plan`);
	await expect(page.getByRole('region', { name: 'Plan' })).toBeInViewport();
	for (const path of ['versions', 'brief', 'feedback', 'delivery', 'history']) {
		expect((await page.goto(`/projects/${seed.project_visible}/${path}`))?.status(), path).toBe(200);
	}
	for (const path of ['/?view=board', '/?filter=late', '/?archived=1']) {
		expect((await page.goto(path))?.status(), path).toBe(200);
	}
});

test('a_question_about_the_plan_reaches_the_lead_and_can_be_marked_answered', async ({ page, playwright }) => {
	await signInAs(page, seed.lead_email);
	expect((await page.request.post(`/api/projects/${seed.project_visible}/plan/send`)).ok()).toBeTruthy();
	const riya = await playwright.request.newContext({ baseURL: WEB });
	expect((await riya.post('/api/test/sign-in-as', { data: { email: seed.client_email } })).status()).toBe(204);
	const asked = await riya.post(`/api/projects/${seed.project_visible}/plan/question`, { data: { text: 'Can Friday move?' } });
	expect(asked.status()).toBe(201);
	await riya.dispose();
	await open(page, '/');
	const row = page.getByTestId('needs-you').getByTestId('thing').filter({ hasText: 'Riya has a question about the plan' });
	await expect(row).toContainText('“Can Friday move?”');
	await row.getByRole('button', { name: /^Mark as answered/ }).click();
	await expect(row).toHaveCount(0);
});

test.describe('the big world', () => {
	test.describe.configure({ timeout: 180_000 });
	test('forty_milestones_stay_readable_without_sideways_scroll_and_axe_clean', async ({ page, request }) => {
		const big = await request.post(`${API}/api/test/client-home-fixture`, { data: { size: 'big' } });
		expect(big.ok()).toBeTruthy();
		const { long_run } = await big.json();
		await signInAs(page, seed.lead_email);
		for (const width of [1440, 1024, 390]) {
			await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
			for (const path of ['/', `/projects/${long_run}`, `/projects/${long_run}?open=people`]) {
				await open(page, path);
				expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), `${path} at ${width}`).toBeLessThanOrEqual(0);
				const r = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
				expect(r.violations, `${path} at ${width}`).toEqual([]);
				// One orange button per view (an open panel is its own view).
				const orange = await page.evaluate(
					() =>
						[...document.querySelectorAll('main .btn')].filter(
							(b) => !b.closest('.ui-side') && b.getClientRects().length > 0 && getComputedStyle(b).backgroundColor === 'rgb(226, 111, 38)'
						).length
				);
				expect(orange, `${path} at ${width}`).toBeLessThanOrEqual(1);
			}
		}
		await open(page, `/projects/${long_run}`);
		await openMilestone(page, 'Step 40');
		await expect(page.getByTestId('milestone-panel')).toBeVisible();
	});
});

test('an_artist_lands_on_rows_without_the_leads_buttons', async ({ page }) => {
	await signInAs(page, seed.artist_email);
	await open(page, '/projects');
	await expect(page.getByTestId('project-row').filter({ hasText: 'Alpha' })).toBeVisible();
	await expect(page.locator('main')).not.toContainText('KES-1');
	await page.getByRole('link', { name: 'Alpha' }).click();
	await expect(page.getByRole('heading', { name: 'Alpha' })).toBeVisible();
	await page.getByRole('button', { name: 'More for Alpha', exact: true }).click();
	await expect(page.getByRole('menuitem')).toHaveText(['Review rounds']);
	expect((await page.request.put(`/api/projects/${seed.project_visible}/plan/table`, { data: { rows: [] } })).status()).toBe(404);
});

test('undo_takes_back_a_date_changed_in_the_row', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}`);
	const dates = rowOf(page, 'Modelling').getByRole('button', { name: /^Dates of Modelling/ });
	await dates.click();
	const picker = page.getByRole('dialog');
	await picker.getByRole('button', { name: /, 4 March 2030/ }).click();
	await picker.getByRole('button', { name: /, 6 March 2030/ }).click();
	await expect(dates).toContainText('Mon 4 Mar 2030 to Wed 6 Mar 2030');
	await toast(page, 'Dates saved').getByRole('button', { name: 'Undo' }).click();
	await expect(dates).toContainText('Fri 1 Mar 2030 to Fri 8 Mar 2030');
	await chooseFrom(page, 'Modelling', 'Move down');
	await expect(page.getByTestId('milestone').first()).toContainText('Layout review');
	await toast(page, 'Order saved.').getByRole('button', { name: 'Undo' }).click();
	await expect(page.getByTestId('milestone').first()).toContainText('Modelling');
});

test('fix_wave_projects_count_note_beside_plan_and_no_sideways_scroll_on_a_phone', async ({ page }) => {
	await signInAs(page, seed.lead_email);
	// The list says how many projects it shows, in words, without a screen reader.
	await open(page, '/projects');
	const rows = await page.getByTestId('project-row').count();
	await expect(page.locator('header.ph .meta')).toHaveText(`${rows} ${rows === 1 ? 'project' : 'projects'}`);
	// The client's note stands beside the plan's own line when there is room.
	const base = `/projects/${seed.project_visible}`;
	await page.setViewportSize({ width: 1280, height: 800 });
	await open(page, base);
	const status = (await page.getByTestId('plan-status').boundingBox())!;
	const note = (await page.getByTestId('client-note').boundingBox())!;
	expect(Math.abs(note.y - status.y), 'same line').toBeLessThan(30);
	expect(note.x).toBeGreaterThan(status.x + status.width - 1);
	// A phone: the note goes under the plan line, and no project tab scrolls the page sideways.
	await page.setViewportSize({ width: 390, height: 800 });
	for (const tab of ['', '/versions', '/files', '/history']) {
		await open(page, base + tab);
		const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
		expect(wide, `sideways scroll on ${tab || 'overview'}`).toBeLessThanOrEqual(0);
	}
	await open(page, base);
	const s2 = (await page.getByTestId('plan-status').boundingBox())!;
	const n2 = (await page.getByTestId('client-note').boundingBox())!;
	expect(n2.y).toBeGreaterThan(s2.y);
});
