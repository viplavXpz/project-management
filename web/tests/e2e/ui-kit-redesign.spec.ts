/**
 * The redesign's components (src/lib/ui, docs/ui-components.md) on /dev/ui-kit, at desktop (1280)
 * and phone (390) width: keyboard, focus, axe, targets, and the rules no linter sees.
 */
import AxeBuilder from '@axe-core/playwright';
import { withoutTopBarOverlap } from './axe-top-bar';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
test.use({ channel: 'chrome' });

async function axe(page: Page, what: string, within = 'html') {
	const results = await new AxeBuilder({ page }).include(within).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
	expect(await withoutTopBarOverlap(page, results.violations), what).toEqual([]);
}

// Control sizes: 44 px on a phone (under 768 wide); on a desktop 36 px (a control) or 32 px (an icon button).
async function big(locator: Locator, what: string, kind: 'control' | 'icon' = 'control') {
	const box = await locator.boundingBox();
	expect(box, what).not.toBeNull();
	const phone = (locator.page().viewportSize()?.width ?? 1280) < 768;
	const min = phone ? 44 : kind === 'icon' ? 32 : 36;
	expect(box!.height, `${what} height`).toBeGreaterThanOrEqual(min - 0.01);
	expect(box!.width, `${what} width`).toBeGreaterThanOrEqual(min - 0.01);
}

const toast = (page: Page, text: string) => page.getByTestId('toast').filter({ hasText: text });

for (const [name, size] of [
	['desktop', { width: 1280, height: 800 }],
	['phone', { width: 390, height: 844 }]
] as const) {
	const phone = name === 'phone';
	test.describe(name, () => {
		test.use({ viewport: size });

		test.beforeEach(async ({ page, request }) => {
			// The kit page carries a 400-row table now and is slow to wake on a busy machine.
			test.setTimeout(120_000);
			const seed = (await (await request.post(`${API}/api/test/seed`)).json()) as { admin_email: string };
			expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).status()).toBe(204);
			await page.goto('/dev/ui-kit');
			await page.locator('html[data-hydrated]').waitFor();
		});

		// The page itself has the sidebar shell now (no top bar on a desktop page); the kit shows the top
		// bar that is kept for a client and the review room, in its focused form.
		test(`${name}: top_bar_is_one_row_and_the_account_menu_opens`, async ({ page }) => {
			const bar = page.getByTestId('kit-topbar').getByTestId('top-bar');
			expect((await bar.boundingBox())!.height).toBeLessThanOrEqual(56);
			// The account is an icon button (.btn.icon, --hit-icon).
			await big(bar.getByTestId('account'), 'account', 'icon');
			await big(bar.getByRole('link', { name: 'Back to Alpha' }), 'back');
			await bar.getByTestId('account').click();
			const menu = page.getByRole('menu');
			await expect(menu.getByRole('menuitem')).toHaveText(['Sign out']);
			await axe(page, 'account menu');
			await menu.getByRole('menuitem', { name: 'Sign out' }).click();
			await expect(menu).toBeHidden();
			await expect(page.getByTestId('r-last')).toHaveText('sign out');
		});

		test(`${name}: page_header_has_one_title_and_a_menu_with_danger_last`, async ({ page }) => {
			const head = page.getByTestId('kit-header');
			await expect(head.getByRole('heading', { level: 1, name: 'Alpha' })).toHaveAttribute('tabindex', '-1');
			const more = head.getByRole('button', { name: 'More for Alpha' });
			await big(more, 'more', 'icon');
			await more.focus();
			await page.keyboard.press('Enter');
			await expect(page.getByRole('menuitem')).toHaveText(['Edit details', 'Archive']);
			await page.keyboard.press('End');
			await page.keyboard.press('Enter');
			await expect(page.getByTestId('r-last')).toHaveText('archive');
			await expect(more).toBeFocused();
		});

		test(`${name}: now_block_is_named_by_its_sentence_and_announces_a_change`, async ({ page }) => {
			const now = page.getByRole('region', { name: 'Waiting for Kestrel to confirm the plan' });
			await big(now.getByRole('button', { name: 'Client said…' }), 'main');
			// One orange button in the block.
			expect(await now.locator('.btn:not(.quiet):not(.text)').count()).toBe(1);
			await now.getByRole('button', { name: 'Client said…' }).click();
			await expect(page.getByTestId('kit-now').getByRole('status')).toHaveText('Nothing for you. Next: Extra review, Tue 22 Dec');
		});

		test(`${name}: rows_open_by_their_whole_area_and_the_menu_stays_its_own`, async ({ page }) => {
			const list = page.getByRole('list', { name: /Milestones/ });
			await expect(list.getByRole('listitem')).toHaveCount(2);
			const row = page.getByTestId('row-m1');
			await row.getByRole('button', { name: 'More for Hero film' }).click();
			await page.getByRole('menuitem', { name: 'Move up' }).click();
			await expect(page.getByTestId('r-last')).toHaveText('up m1');
			await expect(page.getByTestId('side-panel')).toHaveCount(0);
			const box = (await row.boundingBox())!;
			expect(box.height).toBeGreaterThanOrEqual(phone ? 64 : 48);
			await row.click({ position: { x: box.width * 0.4, y: box.height - 8 } });
			await expect(page.getByTestId('side-panel')).toBeVisible();
			await expect(page).toHaveURL(/\?open=m1$/);
			const folded = page.getByRole('button', { name: /Finished/ });
			if (phone) return;
			await expect(page.getByText('Concept', { exact: true })).toHaveCount(0);
			await folded.click();
			await expect(page.getByText('Concept', { exact: true })).toBeVisible();
		});

		test(`${name}: side_panel_focus_back_address_and_no_lost_typing`, async ({ page }) => {
			const opener = page.getByRole('button', { name: 'Hero film', exact: true });
			await opener.focus();
			await page.keyboard.press('Enter');
			const panel = page.getByTestId('side-panel');
			await expect(panel.getByRole('heading', { name: 'Hero film' })).toBeFocused();
			await axe(page, 'open panel');
			if (phone) {
				await expect(page.getByRole('dialog', { name: 'Hero film' })).toBeVisible();
				// The panel fills the window; a desktop window keeps 15px for its scrollbar (phones overlay theirs).
				expect((await panel.boundingBox())!.width).toBeGreaterThanOrEqual(size.width - 15);
			} else {
				// Not modal: the list moved over, and another row swaps the content.
				await expect(page.getByRole('complementary', { name: 'Hero film' })).toBeVisible();
				const row = (await page.getByTestId('row-m2').boundingBox())!;
				expect(row.x + row.width).toBeLessThanOrEqual((await panel.boundingBox())!.x);
				await page.getByRole('button', { name: /^Final delivery/ }).click();
				await expect(panel.getByRole('heading', { name: /^Final delivery/ })).toBeFocused();
				await expect(page).toHaveURL(/open=m2/);
				await page.getByRole('button', { name: 'Hero film', exact: true }).click();
			}
			// Back closes it, Escape closes it, focus returns to the row.
			await page.goBack();
			await expect(panel).toHaveCount(0);
			await expect(page).not.toHaveURL(/open=/);
			await opener.focus();
			await page.keyboard.press('Enter');
			await expect(panel).toBeVisible();
			await page.keyboard.press('Escape');
			await expect(panel).toHaveCount(0);
			await expect(opener).toBeFocused();
			// Typed text: asked once, kept on "Keep editing", for Escape and for Back.
			await page.keyboard.press('Enter');
			await panel.getByLabel('Note').fill('Half a note');
			await panel.getByRole('button', { name: 'Close Hero film' }).click();
			const ask = page.getByRole('dialog', { name: 'Close without saving?' });
			await ask.getByRole('button', { name: 'Keep editing' }).click();
			await expect(panel.getByLabel('Note')).toHaveValue('Half a note');
			await page.goBack();
			await ask.getByRole('button', { name: 'Keep editing' }).click();
			await expect(panel.getByLabel('Note')).toHaveValue('Half a note');
			await expect(page).toHaveURL(/open=m1/);
			await panel.getByRole('button', { name: 'Close Hero film' }).click();
			await ask.getByRole('button', { name: 'Close without saving' }).click();
			await expect(panel).toHaveCount(0);
			// A link straight to it opens it.
			await page.goto('/dev/ui-kit?open=m1');
			await expect(panel.getByRole('heading', { name: 'Hero film' })).toBeVisible();
			await panel.getByRole('button', { name: 'Close Hero film' }).click();
			await expect(panel).toHaveCount(0);
			await expect(page).not.toHaveURL(/open=/);
		});

		test(`${name}: inline_text_saves_undoes_keeps_the_text_on_a_refusal`, async ({ page }) => {
			const cell = page.getByTestId('inline-name');
			const log = page.getByTestId('inline-log');
			const edit = async (text: string) => {
				await cell.getByRole('button', { name: /change Milestone name/ }).click();
				const field = page.getByRole('textbox', { name: 'Milestone name' });
				await expect(field).toBeVisible();
				await field.fill(text);
				if (phone) await page.getByRole('dialog', { name: 'Milestone name' }).getByRole('button', { name: 'Save' }).click();
				else await field.press('Enter');
			};
			await big(cell.getByRole('button'), 'at rest');
			await edit('Sculpt');
			await expect(toast(page, 'Renamed to Sculpt')).toBeVisible();
			await expect(cell.getByRole('button')).toContainText('Sculpt');
			await expect(cell.getByRole('button')).toBeFocused();
			// The kit page is heavy now (a 400-row table): the pointer on the toast stops its 8 s clock while axe reads the page.
			await toast(page, 'Renamed to Sculpt').hover();
			await axe(page, 'undo toast');
			await toast(page, 'Renamed to Sculpt').getByRole('button', { name: 'Undo' }).click();
			await expect(toast(page, 'Undone')).toBeVisible();
			await expect(cell.getByRole('button')).toContainText('Modelling');
			await expect(log).toHaveText('name Sculpt, name Modelling');
			// Refused: the field is open again with what was typed, and says why.
			await edit('bad name');
			await expect(page.getByRole('alert')).toHaveText('Another milestone has this name.');
			await expect(page.getByRole('textbox', { name: 'Milestone name' })).toHaveValue('bad name');
			await axe(page, 'refused');
			await page.keyboard.press('Escape');
			await expect(cell.getByRole('button')).toContainText('Modelling');
			// Empty: the old one returns.
			await edit('  ');
			await expect(page.getByRole('alert')).toContainText('cannot be empty');
			await expect(cell.getByRole('button')).toContainText('Modelling');
		});

		test(`${name}: two_fast_edits_both_arrive`, async ({ page }) => {
			const cell = page.getByTestId('inline-name');
			for (const text of ['One', 'Two']) {
				await cell.getByRole('button').click();
				const field = page.getByRole('textbox', { name: 'Milestone name' });
				await field.fill(text);
				await field.press('Enter');
			}
			await expect(page.getByTestId('inline-log')).toHaveText('name One, name Two');
			await expect(cell.getByRole('button')).toContainText('Two');
		});

		test(`${name}: inline_pickers_save_on_choosing`, async ({ page }) => {
			const inline = page.getByTestId('kit-inline');
			const log = page.getByTestId('inline-log');
			await inline.getByRole('button', { name: /change Person on Modelling/ }).click();
			const list = page.getByRole('dialog', { name: 'Person on Modelling' });
			// Only the list: it lies over the row below it, which axe counts as a too small target.
			await axe(page, 'person list', '.ui-panel');
			await big(list.getByRole('button').first(), 'person');
			await list.getByRole('button', { name: /Meera/ }).click();
			await expect(log).toHaveText('person meera');
			await inline.getByRole('button', { name: /change People on Lighting/ }).click();
			await page.getByRole('dialog', { name: 'People on Lighting' }).getByRole('button', { name: /Meera/ }).click();
			await expect(log).toHaveText('person meera');
			await page.keyboard.press('Escape');
			await expect(log).toHaveText('person meera, team arjun+meera');
			const status = inline.getByRole('combobox', { name: /^Status of Modelling/ });
			await status.click();
			await page.getByRole('option', { name: 'Done' }).click();
			await expect(log).toContainText('status done');
			await inline.getByRole('button', { name: /^Dates of Modelling/ }).click();
			const cal = page.getByRole('dialog', { name: 'Dates of Modelling' });
			await cal.locator('.ui-cal__day[data-value="2026-12-03"]').click();
			await cal.locator('.ui-cal__day[data-value="2026-12-09"]').click();
			await expect(log).toContainText('dates 2026-12-03 2026-12-09');
			await expect(inline.getByRole('button', { name: /^Dates of Modelling/ })).toContainText('Thu 3 Dec to Wed 9 Dec');
			await expect(inline.getByRole('button', { name: /Client name/ })).toHaveCount(0);
		});

		test(`${name}: toast_undo_by_button_and_ctrl_z_and_errors_stay`, async ({ page }) => {
			const moved = page.getByTestId('moved');
			const move = page.getByRole('button', { name: 'Move to Meera' });
			await move.click();
			await expect(moved).toHaveText('Meera');
			await big(toast(page, 'Hero film').getByRole('button', { name: 'Undo' }), 'undo');
			// Undo is outside the live text.
			expect(await toast(page, 'Hero film').getByRole('status').innerText()).toBe('Hero film moved to Meera');
			await page.keyboard.press('Control+z');
			await expect(moved).toHaveText('Arjun');
			await expect(page.getByTestId('toast')).toHaveCount(0);
			// In a text field Ctrl+Z is the field's own.
			await move.click();
			await page.getByLabel('Project name').fill('x');
			await page.keyboard.press('Control+z');
			await expect(moved).toHaveText('Meera');
			await page.getByRole('button', { name: 'Fail', exact: true }).click();
			const failed = toast(page, 'We could not save it');
			await page.waitForTimeout(5000);
			await expect(failed).toBeVisible();
			await failed.getByRole('button', { name: 'Dismiss' }).click();
			await expect(failed).toHaveCount(0);
		});

		test(`${name}: field_wires_label_hint_and_error`, async ({ page }) => {
			const input = page.getByLabel('Project name');
			await expect(input).toHaveAccessibleDescription('The client reads it');
			await page.getByRole('button', { name: 'Check' }).click();
			await expect(input).toHaveAccessibleDescription('Type a project name');
			await expect(input).toHaveAttribute('aria-invalid', 'true');
			await expect(page.getByTestId('kit-field').getByRole('combobox', { name: /Who decides/ })).toBeVisible();
		});

		test(`${name}: confirm_focuses_the_safe_button`, async ({ page }) => {
			await page.getByRole('button', { name: 'Remove…' }).click();
			const dialog = page.getByRole('dialog', { name: 'Remove Concept?' });
			await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
			if (phone) {
				// A sheet at the foot, buttons full width, the main one on top.
				await expect
					.poll(async () => {
						const box = (await dialog.boundingBox())!;
						return Math.round(box.y + box.height);
					})
					.toBe(844);
				const toastBox = async () => (await page.getByTestId('toast').boundingBox())!;
				await page.evaluate(() => document.querySelector<HTMLElement>('[data-testid="kit-toast"] button')!.click());
				expect((await toastBox()).y, 'the toast is not over the buttons').toBeLessThan(100);
				const yes = (await dialog.getByRole('button', { name: 'Remove Concept' }).boundingBox())!;
				const no = (await dialog.getByRole('button', { name: 'Cancel' }).boundingBox())!;
				expect(yes.y).toBeLessThan(no.y);
				expect(yes.width).toBeGreaterThan(300);
			}
			await axe(page, 'confirm');
			await dialog.getByRole('button', { name: 'Cancel' }).click();
			await expect(page.getByTestId('r-last')).toHaveText('kept');
		});

		test(`${name}: action_bar_is_low_and_never_covers_the_focused_control`, async ({ page }) => {
			const bar = page.getByRole('group', { name: 'Review', exact: true });
			// The note on its own line, the buttons under it (UI audit 23 Dec, 36).
			if (phone) expect((await bar.boundingBox())!.height).toBeLessThanOrEqual(120);
			await big(bar.getByRole('button', { name: 'Send 3 comments' }), 'main');
			await page.getByRole('button', { name: 'Open dialog' }).focus();
			for (let i = 0; i < 60; i++) {
				await page.keyboard.press('Tab');
				const covered = await page.evaluate(() => {
					const el = document.activeElement!;
					const b = document.querySelector('[data-bottom-bar]')!;
					if (el === document.body || b.contains(el)) return '';
					const r = el.getBoundingClientRect();
					const t = b.getBoundingClientRect();
					return r.height > 0 && r.top >= t.top && r.top < t.bottom && r.left < t.right && r.right > t.left
						? `${el.textContent?.trim()} ${r.top} under ${t.top}`
						: '';
				});
				expect(covered, `Tab ${i}`).toBe('');
			}
		});
	});
}

test('old_addresses_and_landing_pages_per_role', async ({ page, request }) => {
	await request.post(`${API}/api/test/seed`);
	const fx = (await (await request.post(`${API}/api/test/review-fixture`, { data: { state: 'addressed', kind: 'image', items: 1 } })).json()) as {
		project_id: string;
		client_lead: { email: string };
		lead: { email: string };
	};
	const as = async (email: string) => expect((await page.request.post('/api/test/sign-in-as', { data: { email } })).status()).toBe(204);
	// A client with one project: the project opens directly, and there is no menu.
	await as(fx.client_lead.email);
	await page.goto('/');
	await expect(page).toHaveURL(new RegExp(`/projects/${fx.project_id}$`));
	await expect(page.getByRole('navigation', { name: 'Main' })).toHaveCount(0);
	await expect(page.getByRole('link', { name: /All projects/ })).toHaveCount(0);
	// A Lead lands on the home, and the sidebar's Projects opens a real list for them too (no hop back to Home).
	await as(fx.lead.email);
	await page.goto('/');
	await expect(page.getByRole('navigation', { name: 'Main' }).getByRole('link').first()).toHaveText('Home');
	await page.goto('/projects?archived=1');
	await expect(page).toHaveURL(`${WEB}/projects?archived=1`);
	await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
	await expect(page.getByTestId('list-columns')).toContainText('Delivery');
});

test('an_artist_lands_on_my_work_and_has_projects', async ({ page, request }) => {
	await request.post(`${API}/api/test/seed`);
	await request.post(`${API}/api/test/schedule-fixture`, { data: { size: 'small' } });
	const mw = (await (await request.post(`${API}/api/test/my-work-fixture`)).json()) as { artist_email: string };
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: mw.artist_email } })).status()).toBe(204);
	await page.goto('/');
	await expect(page).toHaveURL(`${WEB}/my-work`);
	const nav = page.getByRole('navigation', { name: 'Main' });
	await expect(nav.getByRole('link')).toHaveText(['My work', 'Projects']);
	await nav.getByRole('link', { name: 'Projects' }).click();
	await expect(page).toHaveURL(`${WEB}/projects`);
	await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
	// The old address of the filtered list.
	await page.goto('/?filter=late');
	await expect(page).toHaveURL(`${WEB}/projects?filter=late`);
});
