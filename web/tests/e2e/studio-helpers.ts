/** The studio's project page in the browser specs: rows, the side panel, "Record the client's answer". */
import { expect, type Locator, type Page } from '@playwright/test';
import { pickDate, pickOption } from './controls';

/** A milestone's row (exact name). */
export const rowOf = (page: Page, name: string): Locator =>
	page.getByTestId('milestone').filter({ has: page.locator('.name').getByRole('button', { name, exact: true }) });

/** The open side panel. */
export const panelOf = (page: Page): Locator => page.getByTestId('side-panel');

/** Open a milestone's panel (nothing when it is open already). */
export async function openMilestone(page: Page, name: string): Promise<Locator> {
	const button = rowOf(page, name).locator('.name').getByRole('button', { name, exact: true });
	if ((await button.getAttribute('aria-expanded')) !== 'true') await button.click();
	const panel = panelOf(page);
	await expect(panel.getByRole('heading', { level: 2, name, exact: true })).toBeVisible();
	return panel;
}

/** "…" of the project ("Project details") or of one of its things ("Remove" of "Modelling"). `where` narrows it when two have the same name. */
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

/** Open "Record the client's answer" from the page's head and wait until it knows what is open. */
export async function openSaid(page: Page): Promise<Locator> {
	// The header offers it, except when a date request is the waiting item that puts the project at risk: then that row carries it.
	const name = "Record the client's answer";
	await page.locator('header').getByRole('button', { name }).or(page.getByRole('main').getByRole('button', { name })).first().click();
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

/** A new milestone through the side panel. */
export async function addMilestone(page: Page, m: { name: string; kind: 'review' | 'internal' | 'delivery'; start: string; end: string }) {
	const panel = panelOf(page);
	if (!(await panel.getByRole('heading', { name: 'New milestone' }).isVisible())) {
		await page.getByRole('button', { name: 'Add milestone' }).first().click();
	}
	await panel.getByLabel('Name').fill(m.name);
	await pickOption(panel.getByLabel('Kind'), { review: 'Review', internal: 'Internal', delivery: 'Final delivery' }[m.kind]);
	await pickDate(panel.getByLabel('Starts'), m.start);
	await pickDate(panel.getByLabel('Ends'), m.end);
	await panel.getByRole('button', { name: 'Add milestone' }).click();
}
