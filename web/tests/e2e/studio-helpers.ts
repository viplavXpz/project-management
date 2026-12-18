/** The studio's project page in the browser specs: rows, the side panel, "Record the client's answer". */
import { expect, type Locator, type Page } from '@playwright/test';
import { pickOption, showMonth } from './controls';

/** A milestone's row (exact name). Its name is a field on a laptop, so the row carries it too. */
export const rowOf = (page: Page, name: string): Locator => page.locator(`[data-testid="milestone"][data-name=${JSON.stringify(name)}]`);

/** The open side panel. */
export const panelOf = (page: Page): Locator => page.getByTestId('side-panel');

/** Open a milestone's panel (nothing when it is open already). */
export async function openMilestone(page: Page, name: string): Promise<Locator> {
	const button = rowOf(page, name).getByTestId('open-milestone');
	if ((await button.getAttribute('aria-expanded')) !== 'true') await button.click();
	const panel = panelOf(page);
	await expect(panel.getByRole('heading', { level: 2, name, exact: true })).toBeVisible();
	return panel;
}

/** The project's Settings, with its fields open (they were panels behind "…" until 18 Dec). */
export async function openSettings(page: Page): Promise<Locator> {
	const settings = page.getByTestId('project-settings');
	const change = settings.getByRole('button', { name: /^(Change|Done) the settings$/ });
	if ((await change.getAttribute('aria-expanded')) !== 'true') await change.click();
	return settings;
}

/** "…" of the project ("Archive project") or of one of its things ("Remove" of "Modelling"). `where` narrows it when two have the same name. */
export async function chooseFrom(where: Page | Locator, menu: string, item: string | RegExp) {
	const page = 'page' in where ? where.page() : where;
	await where.getByRole('button', { name: `More for ${menu}`, exact: true }).click();
	await page.getByRole('menuitem', { name: item }).click();
}

/** The Team page (UX 2.1: the project tab is "Team") (a tab like the others since the 13 Dec screen review; the invitation is behind "Invite someone"). */
export async function openPeople(page: Page): Promise<Locator> {
	await page.getByTestId('project-tab-team').click();
	await expect(page).toHaveURL(/\/people$/);
	await expect(page.getByRole('heading', { name: 'Studio people on this project' }).or(page.getByTestId('contact-setting')).first()).toBeVisible();
	return page.locator('main');
}

/** Open the invitation dialog on the People page. */
export async function openInvite(page: Page): Promise<Locator> {
	await page.getByRole('button', { name: 'Invite someone' }).click();
	return page.getByRole('dialog', { name: /^Invite someone/ });
}

/** Choose who works on something, in a row or the panel. */
export async function pickPeople(page: Page, where: Locator, label: string, names: RegExp[]) {
	await where.getByRole('button', { name: new RegExp(`change People on ${label}$`) }).click();
	const list = page.getByRole('dialog', { name: `People on ${label}` });
	for (const name of names) await list.getByRole('button', { name }).click();
	await page.keyboard.press('Escape');
}

export const said = (page: Page): Locator => page.locator('[role="dialog"].said');

/** Press "Record the client's answer": in the header once the plan was sent, in "…" before. */
export async function pressSaid(page: Page) {
	const name = "Record the client's answer";
	const header = page.locator('header.ph');
	const button = header.getByRole('button', { name });
	const more = header.getByRole('button', { name: /^More for / });
	await button.or(more).first().waitFor();
	if (await button.isVisible()) return button.click();
	await more.click();
	await page.getByRole('menuitem', { name }).click();
}

/** Open "Record the client's answer" from the page's head and wait until it knows what is open. */
export async function openSaid(page: Page): Promise<Locator> {
	await pressSaid(page);
	const dialog = said(page);
	await expect(dialog.getByText('What did they say?')).toBeVisible();
	return dialog;
}

/** Choose answers, say how, write a note and record. */
export async function recordSaid(dialog: Locator, answers: (string | RegExp)[], how: string, note?: string) {
	for (const a of answers) await dialog.getByRole('radio', { name: a }).check();
	await dialog.getByRole('radio', { name: how }).check();
	if (note) await dialog.getByLabel('Note for the record').fill(note);
	await dialog.getByTestId('said-record').click();
	await expect(dialog).toBeHidden();
}

/** The empty row that "Add milestone" opens. */
export const newRow = (page: Page): Locator => page.getByTestId('new-milestone');

/** Choose the first and last day in a date range field. */
export async function pickRange(control: Locator, start: string, end: string) {
	await control.click();
	const calendar = control.page().locator('.ui-cal');
	await showMonth(calendar, start);
	await calendar.locator(`.ui-cal__day[data-value="${start}"]`).first().click();
	await showMonth(calendar, end);
	await calendar.locator(`.ui-cal__day[data-value="${end}"]`).first().click();
}

/** A new milestone in the plan's empty row. */
export async function addMilestone(page: Page, m: { name: string; kind: 'review' | 'internal' | 'delivery'; start: string; end: string }) {
	const row = newRow(page);
	if ((await row.count()) === 0) await page.getByRole('region', { name: 'Plan' }).getByRole('button', { name: 'Add milestone' }).click();
	await row.getByLabel(/^Name of /).fill(m.name);
	await pickOption(row.getByLabel(/^Kind of /), { review: 'Review', internal: 'Internal', delivery: 'Final delivery' }[m.kind]);
	await pickRange(row.getByRole('button', { name: /^Dates of / }), m.start, m.end);
	await row.getByRole('button', { name: 'Add it' }).click();
}
