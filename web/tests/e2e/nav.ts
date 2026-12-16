/**
 * Moving around the new shell the way a person does (UI redesign, Task V1; Task V2 owns it from
 * then on): through the sidebar from 768 px up, through the bottom bar and its More sheet on a
 * phone. The facts read here are the shell's own (plan Task S2): one `nav` named "Main" (or
 * "Settings" in settings mode), the bottom bar's `data-bottom-bar`, the More sheet with Sign out.
 */
import { expect, type Locator, type Page } from '@playwright/test';

/** Under this width the phone layout shows (spec Part 1). */
export const PHONE_WIDTH = 768;

export const isPhone = (page: Page) => (page.viewportSize()?.width ?? 1280) < PHONE_WIDTH;

export const mainNav = (page: Page): Locator => page.getByRole('navigation', { name: 'Main', exact: true });
export const settingsNav = (page: Page): Locator => page.getByRole('navigation', { name: 'Settings', exact: true });
/** The shell's bottom bar: the nav (A11Y-3); action bars and the review's composer sheet carry `data-bottom-bar` too. */
export const bottomBar = (page: Page): Locator => page.locator('nav[data-bottom-bar]');
/** More, found even while the bar hides behind a dialog (so a test can say it is not reachable then). */
export const moreButton = (page: Page): Locator => bottomBar(page).getByRole('button', { name: /^More\b/, includeHidden: true });
/** The More sheet: the dialog that offers Sign out. */
export const moreSheet = (page: Page): Locator => page.getByRole('dialog').filter({ hasText: 'Sign out' });

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** An item's accessible name: its label, then perhaps its count ("Inbox, 2", "Today, 2 of 50"). */
export const itemName = (label: string): RegExp => new RegExp(`^${escape(label)}(?:[,\\s].*)?$`);

/** A count's accessible name (ruling R23): "{label}, {n}", perhaps a word after ("Inbox, 2 waiting"). */
export const countName = (label: string, n: number | string): RegExp => new RegExp(`^${escape(label)}, ${n}\\b`);

/** The sidebar: the innermost element holding both the "Main" (or "Settings") nav and the fold button. */
export const sidebar = (page: Page): Locator =>
	page
		.locator('*', { has: page.getByRole('navigation', { name: /^(Main|Settings)$/ }) })
		.filter({ has: page.getByRole('button', { name: /^(Fold|Open) the sidebar$/ }) })
		.last();

/** The visible Find button (the sidebar's item; the magnifier of the phone's top strip). */
export const findButton = (page: Page): Locator => page.getByRole('button', { name: /^Find\b/ }).filter({ visible: true }).first();

/** Find's box: the dialog with a text field. */
export const findDialog = (page: Page): Locator =>
	page.getByRole('dialog').filter({ has: page.getByRole('combobox').or(page.getByRole('searchbox')).or(page.getByRole('textbox')) });

/** Any control (link, button or menu item) with this name. */
export function control(scope: Page | Locator, name: string | RegExp): Locator {
	return scope
		.getByRole('link', { name, exact: typeof name === 'string' })
		.or(scope.getByRole('button', { name, exact: typeof name === 'string' }))
		.or(scope.getByRole('menuitem', { name, exact: typeof name === 'string' }));
}

export async function hydrated(page: Page) {
	await page.locator('html[data-hydrated]').waitFor();
}

/** The sidebar's Settings item (in its foot). */
export const settingsItem = (page: Page): Locator => page.getByRole('link', { name: /^Settings\b/ }).first();

export async function openMore(page: Page) {
	if (await moreSheet(page).isVisible()) return;
	await moreButton(page).click();
	await expect(moreSheet(page)).toBeVisible();
}

/** Open Settings from the sidebar (from More on a phone); the menu becomes the settings menu. */
export async function openSettings(page: Page) {
	if (isPhone(page)) {
		await openMore(page);
		await moreSheet(page).getByRole('link', { name: /^Settings\b/ }).click();
	} else {
		await settingsItem(page).click();
		await expect(settingsNav(page)).toBeVisible();
	}
	await page.waitForURL(/\/settings(\/|$)/);
	await hydrated(page);
}

/**
 * Open the item `label` from the sidebar, as a person would. On a phone: from the bottom bar when
 * it is one of the first three, else from More. `area: 'Settings'` opens Settings first.
 */
export async function goTo(page: Page, label: string, opts: { area?: 'Settings' } = {}) {
	const name = itemName(label);
	const inSettings = () => /^\/settings(\/|$)/.test(new URL(page.url()).pathname);
	if (opts.area === 'Settings' && !inSettings()) await openSettings(page);
	let link: Locator;
	if (!isPhone(page)) {
		link = (opts.area === 'Settings' ? settingsNav(page) : mainNav(page)).getByRole('link', { name });
		// UX 3.2: a Settings group other than the open page's is folded; its heading opens it.
		if (opts.area === 'Settings' && !(await link.isVisible())) {
			const toggles = settingsNav(page).getByTestId('settings-group-toggle');
			for (let i = 0; i < (await toggles.count()) && !(await link.isVisible()); i++) {
				if ((await toggles.nth(i).getAttribute('aria-expanded')) === 'false') await toggles.nth(i).click();
			}
		}
	} else {
		const inBar = bottomBar(page).getByRole('link', { name });
		if (!opts.area && (await inBar.count()) > 0) {
			link = inBar.first();
		} else {
			await openMore(page);
			link = moreSheet(page).getByRole('link', { name });
		}
	}
	const href = await link.getAttribute('href');
	await link.click();
	if (href) {
		const path = new URL(href, page.url()).pathname;
		await page.waitForURL((u) => u.pathname === path);
	}
	await hydrated(page);
}
