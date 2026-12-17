/**
 * The floating and fixed pieces in the new layout (UI redesign spec Part 2, "Floating and fixed
 * pieces", row by row; plan Task S5; rulings R8, R25). Nothing that floats or sticks may hide a
 * control: not the bottom bar, an action bar, the settings Save bar, the call card or a toast.
 *
 * The page area is `main#main`: beside the sidebar from 768 px (its left edge is the sidebar's
 * width, `--page-left`), the whole width on a phone. At 1366x768 and 390x844.
 *
 * A toast and the shared confirm are shown through the app's own modules (`toast()`,
 * `confirmAction()`), imported in the page from the dev server, so the check is about where they
 * sit, not about the action that would show them.
 */
import { expect, test, type Locator, type Page } from '@playwright/test';
import { callingOn, fakeSoftphone } from './calls';
import { bottomBar, goTo, hydrated, moreButton, moreSheet, sidebar } from './nav';
import { reachable } from './reach';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB });
test.describe.configure({ timeout: 420_000 });

const DESKTOP = { width: 1366, height: 768 };
const PHONE = { width: 390, height: 844 };

type Box = { x: number; y: number; width: number; height: number };

let world: UxWorld;

test.beforeEach(async ({ context, request }) => {
	await localOnly(context);
	world = await uxWorld(request);
});

async function open(page: Page, path: string) {
	const res = await page.goto(path);
	expect(res?.status() ?? 0, `${path} answers`).toBeLessThan(400);
	await hydrated(page);
	await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
}

async function box(l: Locator, what: string): Promise<Box> {
	const b = await l.boundingBox();
	expect(b, `${what} has a box`).not.toBeNull();
	return b!;
}

const centre = (b: Box) => b.x + b.width / 2;
const main = (page: Page) => page.locator('main#main');

/**
 * The address the page loaded one of the app's own modules from (the dev server may add a
 * `?t=` after a change), so `import()` in the page gets that very module, not a second copy.
 */
async function moduleUrl(page: Page, path: string): Promise<string> {
	const url = await page.evaluate((p) => {
		const loaded = performance.getEntriesByType('resource').map((e) => e.name).filter((n) => new URL(n).pathname === p);
		return loaded.at(-1) ?? p;
	}, path);
	return url;
}

/** Show a toast through the app's own toast module (the one the Toaster draws). */
async function showToast(page: Page, text: string) {
	const url = await moduleUrl(page, '/src/lib/ui/toast.svelte.ts');
	await page.evaluate(
		async ([u, t]) => {
			const m = (await import(/* @vite-ignore */ u)) as { toast: (text: string) => void };
			m.toast(t);
		},
		[url, text]
	);
	const toast = page.getByTestId('toast').filter({ hasText: text });
	await expect(toast).toBeVisible();
	return toast;
}

/** Ask the shared confirm (the kit's Dialog, drawn by ConfirmHost); `items` makes a long one. */
async function showConfirm(page: Page, items = 0) {
	const url = await moduleUrl(page, '/src/lib/ui/confirm.svelte.ts');
	await page.evaluate(
		async ([u, n]) => {
			const m = (await import(/* @vite-ignore */ u as string)) as {
				confirmAction: (r: { title: string; body: string; confirmLabel: string; items?: string[] }) => Promise<boolean>;
			};
			const items = Array.from({ length: n as number }, (_, i) => `Line ${i + 1} of a long list`);
			void m.confirmAction({ title: 'Floating check', body: 'Where this sits.', confirmLabel: 'Fine', ...(items.length ? { items } : {}) });
		},
		[url, items]
	);
	const dialog = page.getByRole('dialog', { name: 'Floating check' });
	await expect(dialog).toBeVisible();
	// Bits animates it in.
	await page.waitForTimeout(300);
	return dialog;
}

/** The box is inside the window. */
function expectInside(b: Box, size: { width: number; height: number }, what: string) {
	expect(b.x, `${what}: left edge in the window`).toBeGreaterThanOrEqual(-1);
	expect(b.y, `${what}: top edge in the window`).toBeGreaterThanOrEqual(-1);
	expect(b.x + b.width, `${what}: right edge in the window`).toBeLessThanOrEqual(size.width + 1);
	expect(b.y + b.height, `${what}: bottom edge in the window`).toBeLessThanOrEqual(size.height + 1);
}

/** The window's width less its scrollbar: what a `position: fixed; left: 0; right: 0` piece spans. */
const innerWidth = (page: Page) =>
	page.evaluate(() => {
		const probe = document.createElement('div');
		probe.style.cssText = 'position:fixed;left:0;right:0;top:0;height:1px;visibility:hidden';
		document.body.append(probe);
		const w = probe.getBoundingClientRect().width;
		probe.remove();
		return w;
	});

/** The sidebar's own width now (236 open, 64 folded). */
async function sidebarWidth(page: Page): Promise<number> {
	return (await box(sidebar(page), 'the sidebar')).width;
}

test('a toast sits at the bottom centre of the page area, with the sidebar open and folded, and above the bottom bar on a phone', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await expect(page.getByRole('button', { name: 'Fold the sidebar' })).toBeVisible();
	let toast = await showToast(page, 'Toast beside the open sidebar');
	expect(Math.abs(centre(await box(toast, 'the toast')) - centre(await box(main(page), 'main'))), 'open: centred on main').toBeLessThanOrEqual(2);
	expect(centre(await box(toast, 'the toast')), 'not the window centre').not.toBeCloseTo(DESKTOP.width / 2, 0);

	await page.getByRole('button', { name: 'Fold the sidebar' }).click();
	await expect(page.getByRole('button', { name: 'Open the sidebar' })).toBeVisible();
	await expect.poll(() => sidebarWidth(page)).toBeLessThan(70);
	toast = await showToast(page, 'Toast beside the folded sidebar');
	await expect
		.poll(async () => Math.abs(centre(await box(toast, 'the toast')) - centre(await box(main(page), 'main'))), { message: 'folded: centred on main' })
		.toBeLessThanOrEqual(2);
	// Put the sidebar back for the next test of this browser.
	await page.getByRole('button', { name: 'Open the sidebar' }).click();

	await page.setViewportSize(PHONE);
	await open(page, '/');
	toast = await showToast(page, 'Toast on a phone');
	const t = await box(toast, 'the toast');
	expect(Math.abs(centre(t) - centre(await box(main(page), 'main'))), 'phone: centred on main').toBeLessThanOrEqual(2);
	const bar = await box(bottomBar(page), 'the bottom bar');
	expect(t.y + t.height, 'the toast is above the bottom bar').toBeLessThanOrEqual(bar.y);
	expect(await reachable(moreButton(page)), 'More stays reachable under a toast').toBe(true);
});

test('a dialog is centred over the page area; on a phone it covers the bottom bar', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	let dialog = await showConfirm(page);
	expect(Math.abs(centre(await box(dialog, 'the dialog')) - centre(await box(main(page), 'main'))), 'centred on main').toBeLessThanOrEqual(2);
	expectInside(await box(dialog, 'the dialog'), DESKTOP, 'the dialog');
	await expect(page.locator('html')).toHaveAttribute('data-dialog-open', '');
	await page.keyboard.press('Escape');
	await expect(dialog).toHaveCount(0);
	await expect(page.locator('html')).not.toHaveAttribute('data-dialog-open', /.*/);
	// With the sidebar folded too.
	await page.getByRole('button', { name: 'Fold the sidebar' }).click();
	await expect.poll(() => sidebarWidth(page)).toBeLessThan(70);
	dialog = await showConfirm(page);
	await expect
		.poll(async () => Math.abs(centre(await box(dialog, 'the dialog')) - centre(await box(main(page), 'main'))), { message: 'folded: centred on main' })
		.toBeLessThanOrEqual(2);
	await page.keyboard.press('Escape');
	await expect(dialog).toHaveCount(0);
	await page.getByRole('button', { name: 'Open the sidebar' }).click();

	await page.setViewportSize(PHONE);
	await open(page, '/');
	await expect(bottomBar(page)).toBeVisible();
	dialog = await showConfirm(page);
	expectInside(await box(dialog, 'the dialog'), PHONE, 'the dialog');
	await expect(page.locator('html')).toHaveAttribute('data-dialog-open', '');
	expect(await reachable(moreButton(page)), 'the bottom bar behind the dialog').toBe(false);
	await page.keyboard.press('Escape');
	await expect(dialog).toHaveCount(0);
	await expect(moreButton(page)).toBeVisible();
	expect(await reachable(moreButton(page)), 'the bottom bar is back').toBe(true);
});

test('R34: a phone sheet keeps Tab inside it (the bottom bar and More are not reachable by tap or Tab); a long one scrolls inside itself with its buttons in view, at 390x844 and 390x600', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	for (const size of [PHONE, { width: 390, height: 600 }]) {
		await page.setViewportSize(size);
		await open(page, '/');
		await expect(bottomBar(page)).toBeVisible();
		const dialog = await showConfirm(page, 60);
		const d = await box(dialog, 'the sheet');
		expectInside(d, size, 'the long sheet');
		expect(await dialog.evaluate((el) => el.scrollHeight > el.clientHeight), 'it scrolls inside itself').toBe(true);
		const fine = dialog.getByRole('button', { name: 'Fine' });
		const cancel = dialog.getByRole('button', { name: 'Cancel' });
		expect(await reachable(fine), `the main button at ${size.width}x${size.height}`).toBe(true);
		expect(await reachable(cancel), `Cancel at ${size.width}x${size.height}`).toBe(true);
		expect(await reachable(moreButton(page)), 'More by tap').toBe(false);
		for (let i = 0; i < 12; i++) {
			await page.keyboard.press('Tab');
			expect(await dialog.evaluate((el) => el.contains(document.activeElement)), `Tab ${i + 1} stays in the sheet`).toBe(true);
		}
		await page.keyboard.press('Escape');
		await expect(dialog).toHaveCount(0);
	}
});

test('a side panel at 1366 folds the sidebar and narrows the page; closing it opens the sidebar again', async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.lead_artist.email);
	await open(page, `/projects/${world.detail.project}`);
	await expect(page.getByRole('button', { name: 'Fold the sidebar' })).toBeVisible();
	const name = page.getByTestId('milestone').locator('.name').getByRole('button', { name: 'Modelling', exact: true });
	await name.click();
	const panel = page.getByTestId('side-panel');
	await expect(panel).toBeVisible();
	await expect(page.locator('html')).toHaveAttribute('data-side-panel', /.*/);
	await expect(page.getByRole('button', { name: 'Open the sidebar' })).toBeVisible();
	await expect.poll(() => sidebarWidth(page)).toBeLessThan(70);
	// The page narrows: nothing of it is under the panel.
	const p = await box(panel, 'the panel');
	await expect.poll(async () => {
		const m = await box(main(page), 'main');
		return m.x + m.width;
	}, { message: "main's right edge is at the panel's left edge or before" }).toBeLessThanOrEqual(p.x + 1);
	await page.keyboard.press('Escape');
	await expect(panel).toHaveCount(0);
	await expect(page.locator('html')).not.toHaveAttribute('data-side-panel', /.*/);
	await expect(page.getByRole('button', { name: 'Fold the sidebar' })).toBeVisible();
	await expect(name).toBeFocused();
});

test("the settings Save bar sits right on the phone's bottom bar; both can be pressed", async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, '/settings/sales/day');
	// The shared Save bar (`SaveBar`): the bar is `settings-save-bar`, its button `settings-save-bar-button`.
	const saveBar = page.getByTestId('settings-save-bar');
	const save = page.getByTestId('settings-save-bar-button');
	await expect(save).toBeVisible();
	// Its foot sticks while the form scrolls under it.
	await page.evaluate(() => window.scrollTo(0, 0));
	const bar = await box(bottomBar(page), 'the bottom bar');
	const foot = await box(saveBar, 'the Save bar');
	expect(Math.abs(foot.y + foot.height - bar.y), "the Save bar's bottom edge is the bottom bar's top edge").toBeLessThanOrEqual(1);
	expect(await reachable(save), 'Save').toBe(true);
	expect(await reachable(moreButton(page)), 'More').toBe(true);
	// A toast then sits above both.
	const toast = await box(await showToast(page, 'Saved over the Save bar'), 'the toast');
	expect(toast.y + toast.height, 'the toast is above the Save bar').toBeLessThanOrEqual(foot.y);
	expect(await reachable(save), 'Save, with the toast').toBe(true);
});

test('during a call on a phone the call strip sits on the bottom bar and every row of Today can be pressed', async ({ page, request }) => {
	const rep = world.people.rep;
	const lead = world.sales.called_today[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	// Opening Today asks for fresh leads when the day is short; they would land in the list while
	// the test walks its rows (three more rows, and the last one moves off the end after the final
	// scroll). Today's own tests cover the top-up.
	await page.route('**/api/sales/today/top-up', (r) => r.fulfill({ status: 200, json: { queued: false } }));
	// The call starts in the browser on a laptop (under 640 px "Call" goes from the rep's own
	// phone); the window then narrows to a phone's, and the call stays (as shell.spec's).
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await page.setViewportSize(PHONE);
	// On a phone the lead's own bar stands where the app's menu was: Back to Leads, then the menu's Today.
	await page.getByTestId('back-link').click();
	await expect(page).toHaveURL(/\/sales\/people$/);
	await goTo(page, 'Today');
	await expect(card).toBeVisible();

	const bar = await box(bottomBar(page), 'the bottom bar');
	const strip = await box(card, 'the call strip');
	expect(Math.abs(strip.y + strip.height - bar.y), 'the strip sits right on the bottom bar').toBeLessThanOrEqual(1);
	expect(strip.x, 'the strip spans the width').toBeLessThanOrEqual(1);
	expect(strip.width, 'the strip spans the width').toBeGreaterThanOrEqual((await innerWidth(page)) - 1);
	expect(await reachable(card.getByTestId('call-hang-up')), 'Hang up').toBe(true);

	// Every row's button, brought into view the way the browser does, is above the strip.
	const buttons = page.getByTestId('today-list').locator('a[href], button');
	const n = await buttons.count();
	expect(n, 'Today has rows').toBeGreaterThan(0);
	for (let i = 0; i < n; i++) {
		const b = buttons.nth(i);
		if (!(await b.isVisible())) continue;
		await b.evaluate((el) => el.scrollIntoView({ block: 'end' }));
		expect(await reachable(b), `row control ${i + 1} of ${n} (${(await b.innerText()).trim().slice(0, 30)})`).toBe(true);
	}
	// And at the very end of the page the last one still is.
	await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
	const last = buttons.filter({ visible: true }).last();
	expect(await reachable(last), 'the last row, scrolled to the end').toBe(true);
});

/** The phone's bar at the foot: the app's menu, or on a lead's page the lead's own bar (Call · Log outcome · …) in its place. */
const footBar = (page: Page) => bottomBar(page).or(page.getByTestId('lead-bar'));

/** A call from the lead's page, started on a laptop (under 640 px "Call" goes from the rep's own phone). */
async function startCall(page: Page, request: import('@playwright/test').APIRequestContext, who: 'rep' | 'admin_takes_leads' = 'rep') {
	const rep = world.people[who];
	const lead = world.sales.called_today[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	// Exotel rings our own leg: the phone answers it, and the call is on.
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toHaveAttribute('data-phase', 'on_call');
	return card;
}

test("C1, R35: on a phone a sheet stands on the call strip: its buttons and Hang up can all be pressed", async ({ page, request }) => {
	const card = await startCall(page, request);
	await page.setViewportSize(PHONE);
	const hangUp = card.getByTestId('call-hang-up');
	const check = async (dialog: Locator, what: string) => {
		await page.waitForTimeout(300);
		const strip = await box(card, 'the strip');
		const d = await box(dialog, what);
		expect(Math.abs(strip.y + strip.height - PHONE.height), `${what}: the strip is at the window's foot (the bar is hidden)`).toBeLessThanOrEqual(1);
		expect(Math.abs(d.y + d.height - strip.y), `${what}: the sheet stands on the strip`).toBeLessThanOrEqual(1);
		const buttons = dialog.locator('button:visible');
		const n = await buttons.count();
		expect(n, `${what} has buttons`).toBeGreaterThan(0);
		for (let i = 0; i < n; i++) {
			const b = buttons.nth(i);
			await b.scrollIntoViewIfNeeded();
			expect(await reachable(b), `${what}: ${(await b.innerText()).trim().slice(0, 30)}`).toBe(true);
		}
		expect(await reachable(hangUp), `${what}: Hang up`).toBe(true);
	};
	// The shared confirm (main and Cancel).
	const confirm = await showConfirm(page);
	await check(confirm, 'the confirm');
	await page.keyboard.press('Escape');
	await expect(confirm).toHaveCount(0);
	// The outcome sheet, while the call is on.
	await page.getByTestId('log-outcome').first().click();
	const sheet = page.getByRole('dialog', { name: /^Outcome for / });
	await expect(sheet).toBeVisible();
	await check(sheet, 'the outcome sheet');
	// A tap on the card's Hang up, under the modal sheet, ends the call.
	await hangUp.click();
	await expect(card).not.toHaveAttribute('data-phase', 'on_call');
	await expect(sheet.getByTestId('sheet-hang-up')).toHaveCount(0);
});

test("#2: at 390 the call strip gives the name and the state a line of their own, read in full for a usual name (ringing and on the call); the buttons share the row under it", async ({ page, request }) => {
	const rep = world.people.rep;
	const lead = world.sales.called_today[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toHaveAttribute('data-phase', 'ringing');
	await page.setViewportSize(PHONE);
	await page.waitForTimeout(300);
	const who = card.locator('.who');
	const line = card.locator('.line');
	/** Neither the name nor the state is cut, and both stand above the buttons. */
	const check = async (what: string, buttonsShown: number) => {
		for (const [el, part] of [
			[who, 'the name'],
			[line, 'the state']
		] as const) {
			const cut = await el.evaluate((e) => e.scrollWidth > e.clientWidth + 1);
			expect(cut, `${what}: ${part} is read in full ("${(await el.innerText()).trim()}")`).toBe(false);
		}
		const w = await box(who, 'the name');
		const l = await box(line, 'the state');
		const buttons = card.locator('.actions button');
		expect(await buttons.count()).toBe(buttonsShown);
		for (const b of await buttons.all()) {
			const bb = await box(b, 'a button');
			expect(bb.y, `${what}: ${(await b.innerText()).trim()} is under the name and the state`).toBeGreaterThanOrEqual(Math.max(w.y + w.height, l.y + l.height) - 1);
			expect(await reachable(b), `${what}: ${(await b.innerText()).trim()}`).toBe(true);
		}
		// The window has just narrowed: the strip and the bar settle into place (poll, never a fixed wait).
		await expect
			.poll(
				async () => {
					const bar = await box(footBar(page), 'the bottom bar');
					const strip = await box(card, 'the strip');
					return Math.abs(strip.y + strip.height - bar.y);
				},
				{ message: `${what}: the strip still sits on the bottom bar` }
			)
			.toBeLessThanOrEqual(1);
	};
	// Ringing: "Calling…" beside the name (the name is not said twice).
	// What is drawn is the short form (aria-hidden); the long form with the name stays in the live
	// region, visually hidden (1 px), so a screen reader still hears who is being called.
	await expect(line.locator('.short')).toHaveText('Calling…');
	await expect(line.locator('.short')).toHaveAttribute('aria-hidden', 'true');
	expect(await line.locator('.long').evaluate((e) => e.getBoundingClientRect().width)).toBeLessThanOrEqual(1);
	await expect(line.locator('.long')).toContainText('Calling');
	await check('ringing', 1);
	await who.evaluate((e) => (e.dataset.name = e.textContent ?? ''));
	await who.evaluate((e) => (e.textContent = 'Priyanka Venkataraman'));
	await check('ringing, a 21-letter name', 1);
	await who.evaluate((e) => (e.textContent = e.dataset.name ?? ''));
	// Exotel rings our own leg: the phone answers it, and the call is on.
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('', ''));
	await expect(card).toHaveAttribute('data-phase', 'on_call');
	await check(`on the call, the lead's own name`, 3);
	// A usual long name (21 letters), drawn in the strip's own place.
	await who.evaluate((e) => (e.textContent = 'Priyanka Venkataraman'));
	await check('on the call, a 21-letter name', 3);
});

/** Follow a link inside the app's own root, so the router takes it (a reload would end the browser's phone). */
async function follow(page: Page, href: string) {
	await page.evaluate((h) => {
		const a = Object.assign(document.createElement('a'), { href: h });
		document.getElementById('main')?.append(a);
		a.click();
	}, href);
	await page.waitForURL((u) => u.pathname === href);
	await hydrated(page);
}

/** The phone's on-screen keyboard, this many px tall. */
const KEYBOARD = 300;

/**
 * The keyboard comes up on a 390x844 phone, as iOS Safari and Chrome on Android lay it out: the
 * layout viewport (the window, `innerHeight`, every `position: fixed` piece's frame) stays 844
 * tall; only the VISUAL viewport shrinks to the 544 px above the keyboard (and pans, its
 * `offsetTop`, when the page under it scrolls). Faked by overriding the visual viewport's
 * `height` and `offsetTop` and firing its own `resize` and `scroll` events; the window is not
 * resized. The visible foot is then at `offsetTop + height` in the layout viewport.
 */
async function keyboardShows(page: Page, offsetTop = 0) {
	await page.evaluate(
		([h, t]) => {
			const vv = window.visualViewport!;
			Object.defineProperty(vv, 'height', { configurable: true, get: () => h });
			Object.defineProperty(vv, 'offsetTop', { configurable: true, get: () => t });
			vv.dispatchEvent(new Event('resize'));
			vv.dispatchEvent(new Event('scroll'));
		},
		[PHONE.height - KEYBOARD, offsetTop]
	);
	// The bar hides for it (as the action bar does).
	await expect(footBar(page), 'the bottom bar hides for the keyboard').toBeHidden();
	return offsetTop + PHONE.height - KEYBOARD;
}

async function keyboardGoes(page: Page) {
	await page.evaluate(() => {
		const vv = window.visualViewport! as unknown as Record<string, unknown>;
		delete vv.height;
		delete vv.offsetTop;
		window.visualViewport!.dispatchEvent(new Event('resize'));
		window.visualViewport!.dispatchEvent(new Event('scroll'));
	});
	await expect(footBar(page), 'the bottom bar is back').toBeVisible();
}

test("the keyboard up during a call on a phone: the bottom bar hides; the call strip and the Save bar stand at the visible viewport's foot, above the keyboard; the focused field and every button can be reached", async ({ page, request }) => {
	// The Admin who takes leads: she can call, and open Settings > Sales.
	const card = await startCall(page, request, 'admin_takes_leads');
	await page.setViewportSize(PHONE);
	const hangUp = card.getByTestId('call-hang-up');

	/** The strip stands on the keyboard (at the visible foot), and its buttons can all be pressed. */
	const stripAtFoot = async (foot: number, what: string) => {
		await page.waitForTimeout(200);
		const strip = await box(card, `${what}: the strip`);
		expect(Math.abs(strip.y + strip.height - foot), `${what}: the strip's bottom is the visible foot (${foot}), not the window's (${PHONE.height})`).toBeLessThanOrEqual(1);
		await expect(page.locator('html'), `${what}: html[data-keyboard] while the keyboard is up`).toHaveAttribute('data-keyboard', '');
		for (const b of await card.locator('button:visible').all()) {
			expect(await reachable(b), `${what}: the strip's ${(await b.innerText()).trim()}`).toBe(true);
		}
		return strip;
	};
	/** The focused field, brought into view the way the browser does, is in the visible area above `over`. */
	const fieldInView = async (field: Locator, over: Box, top: number, what: string) => {
		await expect(field, `${what}: the field keeps the focus`).toBeFocused();
		await field.evaluate((el) => el.scrollIntoView({ block: 'nearest' }));
		const f = await box(field, what);
		expect(f.y + f.height, `${what}: the field is above the strip`).toBeLessThanOrEqual(over.y + 1);
		expect(f.y, `${what}: the field is in the visible area`).toBeGreaterThanOrEqual(top - 1);
		expect(await reachable(field), `${what}: the field can be tapped`).toBe(true);
	};
	/** Every visible button of the page, scrolled to the foot the way the browser does, is above the strip and can be pressed. */
	const buttonsReachable = async (scope: Locator, strip: Locator, what: string) => {
		const buttons = scope.locator('button:visible');
		const n = await buttons.count();
		expect(n, `${what} has buttons`).toBeGreaterThan(0);
		for (let i = 0; i < n; i++) {
			const b = buttons.nth(i);
			await b.evaluate((el) => el.scrollIntoView({ block: 'end' }));
			const bb = await box(b, 'a button');
			const s = await box(strip, 'the strip');
			const name = (await b.innerText()).trim().slice(0, 30);
			expect(bb.y + bb.height, `${what}: button ${i + 1} of ${n} (${name}) is above the strip, out from behind the keyboard`).toBeLessThanOrEqual(s.y + 1);
			expect(await reachable(b), `${what}: button ${i + 1} of ${n} (${name})`).toBe(true);
		}
	};

	// The lead's page: the note box (in Activity, the phone's second tab).
	await page.getByTestId('tab-activity').click();
	const note = page.getByTestId('note-text');
	await note.click();
	let foot = await keyboardShows(page);
	let strip = await stripAtFoot(foot, "the lead's page");
	await fieldInView(note, strip, 0, 'the note');
	await buttonsReachable(main(page), card, "the lead's page");
	expect(await reachable(hangUp), "the lead's page: Hang up").toBe(true);
	// The visual viewport pans (the page under it scrolled): the strip follows it.
	foot = await keyboardShows(page, 120);
	await stripAtFoot(foot, "the lead's page, panned 120 px");
	await keyboardGoes(page);
	// The keyboard gone, the lead's bar is back and the strip stands on it again.
	const bar = await box(footBar(page), 'the bottom bar');
	strip = await box(card, 'the strip');
	expect(Math.abs(strip.y + strip.height - bar.y), 'the strip is back on the bottom bar').toBeLessThanOrEqual(1);
	await expect(page.locator('html')).not.toHaveAttribute('data-keyboard');

	// A settings page with its Save bar.
	await follow(page, '/settings/sales/day');
	await expect(card).toBeVisible();
	const save = page.getByTestId('settings-save-bar-button');
	await expect(save).toBeVisible();
	// The field nearest the foot: the hardest one to keep clear of the Save bar.
	const typed = main(page).locator('input:visible:not([type=checkbox]):not([type=radio]), textarea:visible');
	expect(await typed.count(), 'The day has fields to type in').toBeGreaterThan(0);
	const field = page.locator(`[id="${await typed.last().getAttribute('id')}"]`);
	await field.click();
	foot = await keyboardShows(page);
	strip = await stripAtFoot(foot, 'Settings > The day');
	const saveBar = await box(page.getByTestId('settings-save-bar'), 'the Save bar');
	expect(Math.abs(saveBar.y + saveBar.height - strip.y), 'the Save bar stands right on the strip, above the keyboard').toBeLessThanOrEqual(1);
	expect(await reachable(save), 'Save').toBe(true);
	await fieldInView(field, saveBar, 0, 'the last field');
	await buttonsReachable(main(page), card, 'Settings > The day');
	await keyboardGoes(page);
	await expect(card).toHaveAttribute('data-phase', 'on_call');
});

test('I2: with the outcome sheet holding the focus, the keyboard can still hang up', async ({ page, request }) => {
	const card = await startCall(page, request);
	// A tablet: the outcome form is a sheet, and the call is in this browser.
	await page.setViewportSize({ width: 700, height: 900 });
	await page.getByTestId('log-outcome').first().click();
	const sheet = page.getByRole('dialog', { name: /^Outcome for / });
	await expect(sheet).toBeVisible();
	// Something typed: Escape no longer closes it.
	await sheet.getByTestId('wrapup-remark').fill('Talked about the brochure');
	await page.keyboard.press('Escape');
	await expect(sheet).toBeVisible();
	const hang = sheet.getByTestId('sheet-hang-up');
	await expect(hang).toBeVisible();
	for (let i = 0; i < 60 && !(await hang.evaluate((el) => el === document.activeElement)); i++) await page.keyboard.press('Tab');
	await expect(hang).toBeFocused();
	await page.keyboard.press('Enter');
	await expect(card).not.toHaveAttribute('data-phase', 'on_call');
	await expect(sheet.getByTestId('sheet-hang-up')).toHaveCount(0);
});

test('I1: during a call a toast stays clear of the call card at 1024 and 768', async ({ page, request }) => {
	const card = await startCall(page, request);
	for (const size of [{ width: 1024, height: 768 }, { width: 768, height: 1024 }]) {
		await page.setViewportSize(size);
		await page.waitForTimeout(300);
		const toast = await showToast(page, `Toast beside the call at ${size.width}`);
		await expect
			.poll(async () => {
				const t = await box(toast, 'the toast');
				const c = await box(card, 'the card');
				const across = t.x < c.x + c.width && t.x + t.width > c.x;
				const down = t.y < c.y + c.height && t.y + t.height > c.y;
				// The card sits with the Call button at the top of the lead's page on a wide window
				// (ruling 2), or on the bottom bar on a phone: the toast covers it in neither place.
				return !(across && down);
			}, { message: `the toast does not cover the card at ${size.width}` })
			.toBe(true);
		for (const name of ['Mute', 'Keypad', 'Hang up']) {
			expect(await reachable(card.getByRole('button', { name: new RegExp(`^${name}\\b`) })), `${name} at ${size.width}`).toBe(true);
		}
	}
});

test('M3: the full screen without the Fullscreen API (iOS) covers the call card too', async ({ page, request }) => {
	await page.addInitScript(() => {
		// As on an iPhone: no element can go full screen, so the stage fills the window itself.
		Object.defineProperty(Element.prototype, 'requestFullscreen', { value: undefined, configurable: true });
		Object.defineProperty(Document.prototype, 'fullscreenEnabled', { get: () => false, configurable: true });
	});
	// The Admin who takes leads: she can call, and open any project's brief.
	const card = await startCall(page, request, 'admin_takes_leads');
	const seed = world.fixtures.seed as { project_visible: string };
	const made = await page.request.post('/api/test/media-fixture', { data: { project_id: seed.project_visible, kind: 'brief', fixture: 'image' } });
	expect(made.ok(), await made.text()).toBeTruthy();
	// Moving within the app keeps the call (a reload would end the browser's phone).
	await page.evaluate((href) => {
		// Inside the app's own root, so the router takes the link.
		const a = Object.assign(document.createElement('a'), { href });
		document.getElementById('main')?.append(a);
		a.click();
	}, `/projects/${seed.project_visible}/brief`);
	// The studio's brief is a part of Files (`/files#brief`).
	await page.waitForURL((u) => u.pathname.startsWith(`/projects/${seed.project_visible}`));
	await hydrated(page);
	await expect(card).toBeVisible();
	const c = await box(card, 'the card');
	await page.getByTestId('brief-row').first().getByRole('button', { name: /^Look at / }).click();
	// The stage, in its CSS full screen, against the card's place: read at one moment. (A live
	// hint during the call can reload the brief and with it the viewer, which leaves full screen:
	// then press Fullscreen again.)
	let seen: { hit: string; stage: number; card: number; flag: boolean } | null = null;
	for (let attempt = 0; attempt < 4 && !seen; attempt++) {
		await page.getByRole('button', { name: 'Fullscreen' }).click();
		if (!(await page.locator('.stage.pseudo').waitFor({ timeout: 3000 }).then(() => true, () => false))) continue;
		await page.waitForTimeout(300);
		seen = await page.evaluate(([x, y]) => {
			const stage = document.querySelector('.stage.pseudo');
			const card = document.querySelector('[data-testid="call-card"]');
			if (!stage || !card) return null;
			const el = document.elementFromPoint(x, y);
			return {
				hit: el && stage.contains(el) ? 'stage' : (el?.outerHTML.slice(0, 80) ?? 'nothing'),
				stage: Number(getComputedStyle(stage).zIndex),
				card: Number(getComputedStyle(card).zIndex),
				flag: document.documentElement.hasAttribute('data-dialog-open')
			};
		}, [c.x + c.width / 2, c.y + c.height / 2]);
	}
	expect(seen, 'the stage in its CSS full screen').not.toBeNull();
	expect(seen!.hit, "the stage is over the call card's place").toBe('stage');
	// Drawn over it too, not only in front of the pointer (the page behind is inert, so a hit
	// test alone passes through a card that still shows): both are fixed in the page's own layer.
	expect(seen!.stage, 'the stage is drawn over the call card').toBeGreaterThan(seen!.card);
	expect(seen!.flag, 'html[data-dialog-open] while it fills the window').toBe(true);
});

test('the call card on a laptop sits at the bottom right of the page area and leaves room for the last row', async ({ page, request }) => {
	const rep = world.people.rep;
	const lead = world.sales.called_today[0];
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(DESKTOP);
	await signInAs(page, rep.email);
	await open(page, `/sales/people/${lead.id}`);
	await page.getByRole('button', { name: `Options for ${lead.phone}` }).click();
	await page.getByRole('menuitem', { name: /^Call/ }).click();
	const card = page.getByTestId('call-card');
	await expect(card).toBeVisible();
	await goTo(page, 'Today');
	const c = await box(card, 'the call card');
	const m = await box(main(page), 'main');
	expect(c.x, 'inside the page area').toBeGreaterThanOrEqual(m.x);
	expect(c.x + c.width, 'at its right').toBeGreaterThan((await innerWidth(page)) - 40);
	expect(c.y + c.height, 'at its bottom').toBeGreaterThan(DESKTOP.height - 40);
	await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
	const last = page.getByTestId('today-list').locator('a[href], button').filter({ visible: true }).last();
	expect(await reachable(last), 'the last row, scrolled to the end').toBe(true);
});

test("the plan table's action bar sits on the phone's bottom bar, and a toast above both", async ({ page }) => {
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.lead_artist.email);
	await open(page, `/projects/${world.detail.project}`);
	await page.getByRole('button', { name: 'Edit the plan' }).click();
	const save = page.getByRole('button', { name: /^(Save plan|Saving)$/ });
	await expect(save).toBeAttached();
	// A plan taller than the window, its top in view: its action bar sticks at the window's foot.
	const form = save.locator('xpath=ancestor::form');
	for (let i = 0; i < 8 && (await box(form, 'the plan')).height < PHONE.height + 200; i++) {
		await page.getByRole('button', { name: 'Add milestone' }).click();
	}
	await form.evaluate((el) => el.scrollIntoView({ block: 'start' }));
	const bar = await box(bottomBar(page), 'the bottom bar');
	const end = await box(save.locator('xpath=..'), "the plan table's action bar");
	expect(Math.abs(end.y + end.height - bar.y), "the action bar's bottom edge is the bottom bar's top edge").toBeLessThanOrEqual(1);
	expect(await reachable(save), 'Save plan').toBe(true);
	expect(await reachable(page.getByRole('button', { name: 'Cancel', exact: true }).last()), 'Cancel').toBe(true);
	expect(await reachable(moreButton(page)), 'More').toBe(true);
	const toast = await box(await showToast(page, 'Toast over the plan'), 'the toast');
	expect(toast.y + toast.height, 'the toast is above the action bar').toBeLessThanOrEqual(end.y);
	expect(await reachable(save), 'Save plan, with the toast').toBe(true);
});

test("the loading bar runs across the top of the page area, from the sidebar's edge", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	// A slow page: its data waits a moment, so the bar shows.
	await page.route('**/__data.json*', async (route) => {
		await new Promise((r) => setTimeout(r, 1500));
		await route.continue();
	});
	await page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: /^Schedule\b/ }).click();
	const line = page.getByTestId('nav-progress');
	await expect(line).toBeAttached();
	// Its box before the growing animation's scale: where it runs.
	const l = await line.evaluate((el) => {
		const s = getComputedStyle(el);
		const x = parseFloat(s.left);
		return { x, y: parseFloat(s.top), right: x + parseFloat(s.width) };
	});
	const left = await sidebarWidth(page);
	expect(Math.abs(l.x - left), 'it starts at the page area').toBeLessThanOrEqual(1);
	expect(l.y, 'at the top').toBeLessThanOrEqual(1);
	expect(l.right, 'to the window edge').toBeGreaterThanOrEqual((await innerWidth(page)) - 1);
	await page.waitForURL((u) => u.pathname === '/schedule');
	await page.unroute('**/__data.json*');
});

test("a menu from the folded sidebar's account button opens to its right, inside the window", async ({ page }) => {
	await page.setViewportSize(DESKTOP);
	await signInAs(page, world.people.admin.email);
	await open(page, '/');
	await page.getByRole('button', { name: 'Fold the sidebar' }).click();
	await expect.poll(() => sidebarWidth(page)).toBeLessThan(70);
	await page.getByTestId('account').click();
	const menu = page.getByRole('menu');
	await expect(menu).toBeVisible();
	const m = await box(menu, 'the menu');
	expectInside(m, DESKTOP, 'the account menu');
	expect(m.x, 'to the right of the folded sidebar').toBeGreaterThanOrEqual((await sidebarWidth(page)) - 1);
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Open the sidebar' }).click();
});

test('the "offline" line sits at the top of the page area', async ({ page }) => {
	await page.clock.install();
	await page.route('**/api/live**', (route) => route.abort());
	await signInAs(page, world.people.admin.email);
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, '/');
		await page.clock.runFor(31_000);
		const line = page.getByText("Offline: changes will appear when you're back online");
		await expect(line).toBeVisible();
		const l = await box(line, 'the offline line');
		const m = await box(main(page), 'main');
		expect(l.y + l.height, 'above the page').toBeLessThanOrEqual(m.y + 1);
		if (size === DESKTOP) {
			expect(Math.abs(l.x - m.x), 'it starts at the page area').toBeLessThanOrEqual(1);
		} else {
			const strip = await box(page.getByTestId('top-strip'), 'the top strip');
			expect(l.y, 'under the top strip').toBeGreaterThanOrEqual(strip.y + strip.height - 1);
		}
	}
});

test('the first-sign-in WhatsApp notice sits at the top of the page area', async ({ page }) => {
	await page.route('**/api/me/notify', async (route) => {
		if (route.request().method() !== 'GET') return route.continue();
		const res = await route.fetch();
		const body = await res.json();
		body.whatsapp = { ...body.whatsapp, available: true, informed: false, phone: body.whatsapp?.phone ?? '+919800000001' };
		body.channels = body.channels ?? {};
		await route.fulfill({ response: res, json: body });
	});
	await signInAs(page, world.people.admin.email);
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, '/');
		const notice = page.getByTestId('whatsapp-notice');
		await expect(notice).toBeVisible();
		const n = await box(notice, 'the notice');
		const m = await box(main(page), 'main');
		expect(n.y + n.height, 'above the page').toBeLessThanOrEqual(m.y + 1);
		expect(Math.abs(n.x - m.x), 'it starts at the page area').toBeLessThanOrEqual(1);
	}
});

test('the preview banner is full width above everything', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	const started = await page.request.post(`/api/admin/preview/${world.people.rep.id}`);
	expect(started.ok(), await started.text()).toBeTruthy();
	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, '/sales/today');
		const banner = await box(page.getByTestId('preview-banner'), 'the banner');
		expect(banner.x).toBeLessThanOrEqual(0);
		expect(banner.y).toBeLessThanOrEqual(0);
		expect(banner.width).toBeGreaterThanOrEqual((await innerWidth(page)) - 1);
		const under = size === DESKTOP ? sidebar(page) : page.getByTestId('top-strip');
		expect((await box(under, 'the sidebar or strip')).y, 'under the banner').toBeGreaterThanOrEqual(banner.y + banner.height - 1);
	}
});

test('a picture in full screen covers the sidebar too', async ({ page }) => {
	const seed = world.fixtures.seed as { project_visible: string; lead_email: string; admin_email: string };
	await signInAs(page, seed.admin_email);
	const client = (world.fixtures.seed as { client_user_id?: string }).client_user_id;
	const made = await page.request.post('/api/test/media-fixture', {
		data: { project_id: seed.project_visible, kind: 'brief', fixture: 'image', ...(client ? { uploaded_by: client } : {}) }
	});
	expect(made.ok(), await made.text()).toBeTruthy();
	await page.setViewportSize(DESKTOP);
	await signInAs(page, seed.lead_email);
	await open(page, `/projects/${seed.project_visible}/brief`);
	await page.getByTestId('brief-row').first().getByRole('button', { name: /^Look at / }).click();
	await page.getByRole('button', { name: 'Fullscreen' }).click();
	await expect.poll(() => page.evaluate(() => document.fullscreenElement?.getAttribute('data-testid') ?? null)).toBe('media-stage');
	const covered = await page.evaluate(() => {
		const side = document.querySelector('[data-sidebar]');
		if (!side) return 'no sidebar';
		const r = side.getBoundingClientRect();
		const hit = document.elementFromPoint(Math.max(1, r.left + r.width / 2), Math.max(1, r.top + 40));
		return hit && document.fullscreenElement?.contains(hit) ? 'covered' : `not covered: ${hit?.outerHTML.slice(0, 80)}`;
	});
	expect(covered).toBe('covered');
	await page.keyboard.press('Escape');
});

test('the Ask panel slides over the page from the right and never moves the sidebar', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	const on = await page.request.put('/api/assistant/settings', { data: { enabled: true, daily_messages: 100, monthly_tokens: 20_000_000 } });
	expect(on.ok(), await on.text()).toBeTruthy();
	await page.setViewportSize(DESKTOP);
	await open(page, '/');
	const before = await box(sidebar(page), 'the sidebar');
	await page.getByTestId('ask-button').filter({ visible: true }).first().click();
	const panel = page.locator('.ask-panel');
	await expect(panel).toBeVisible();
	const p = await box(panel, 'the Ask panel');
	expect(p.x + p.width, 'from the right').toBeGreaterThanOrEqual((await innerWidth(page)) - 1);
	await expect(page.getByRole('button', { name: 'Fold the sidebar' })).toBeVisible();
	await page.waitForTimeout(300);
	expect(await box(sidebar(page), 'the sidebar'), 'the sidebar did not move or fold').toEqual(before);
	await expect(page.locator('html')).not.toHaveAttribute('data-side-panel', /.*/);
});

test('a walk-through step on a menu item points at the sidebar item, and on a phone opens More first', async ({ page }) => {
	await signInAs(page, world.people.admin.email);
	/** A walk-through of one step on a menu item, added to the app's own catalogue and started. */
	const start = async (target: string) => {
		const urls = [await moduleUrl(page, '/src/lib/guides/catalogue.ts'), await moduleUrl(page, '/src/lib/guides/run.svelte.ts')];
		return page.evaluate(
			async ([catUrl, runUrl, t]) => {
				const cat = (await import(/* @vite-ignore */ catUrl)) as { GUIDES: unknown[] };
				const run = (await import(/* @vite-ignore */ runUrl)) as { guides: { start: (id: string) => boolean } };
				const id = `floating-${t}`;
				if (!cat.GUIDES.some((g) => (g as { id: string }).id === id)) {
					cat.GUIDES.push({ id, title: 'Menu item', when: 'test', steps: [{ page: '/', target: t, text: 'Press it.' }] });
				}
				return run.guides.start(id);
			},
			[...urls, target]
		);
	};
	const hole = page.locator('.guide mask rect[fill="black"]');

	for (const size of [DESKTOP, PHONE]) {
		await page.setViewportSize(size);
		await open(page, '/');
		expect(await start('nav-parked'), 'the walk-through starts').toBe(true);
		await expect(hole).toHaveCount(1);
		const item = size === DESKTOP ? page.getByRole('navigation', { name: 'Main', exact: true }).getByRole('link', { name: /^Parked\b/ }) : moreSheet(page).getByRole('link', { name: /^Parked\b/ });
		if (size === PHONE) await expect(moreSheet(page), 'More opened for the step').toBeVisible();
		await expect(item).toBeVisible();
		// The clear window round the item, once a sheet that slid in has settled.
		await expect
			.poll(
				async () => {
					const i = await box(item, 'the item');
					const h = await hole.evaluate((el) => ({ x: Number(el.getAttribute('x')), y: Number(el.getAttribute('y')), w: Number(el.getAttribute('width')), h: Number(el.getAttribute('height')) }));
					return h.x <= i.x && h.y <= i.y && h.x + h.w >= i.x + i.width && h.y + h.h >= i.y + i.height;
				},
				{ message: 'the window round the item' }
			)
			.toBe(true);
		await page.keyboard.press('Escape');
		await expect(hole).toHaveCount(0);
		if (size === PHONE && (await moreSheet(page).isVisible())) await page.keyboard.press('Escape');
	}
});

test('Escape gives the focus back: the phone outcome sheet, and the consent asked after a change (FIND-1)', async ({ page }) => {
	// The outcome sheet: a phone, the lead page's "Log an outcome".
	await page.setViewportSize(PHONE);
	await signInAs(page, world.people.sales_lead.email);
	await open(page, `/sales/people/${world.detail.sales_person}`);
	const log = page.getByTestId('log-outcome').first();
	await log.click();
	const sheet = page.getByRole('dialog', { name: /^Outcome for / });
	await expect(sheet).toBeVisible();
	await page.waitForTimeout(300);
	await page.keyboard.press('Escape');
	await expect(sheet).toHaveCount(0);
	await expect(log).toBeFocused();

	// The consent question, chained from the change dialog.
	await page.setViewportSize(DESKTOP);
	const [y, m, d] = world.today.split('-').map(Number);
	const from = new Date(Date.UTC(y, m - 1, d - 3)).toISOString().slice(0, 10);
	await signInAs(page, world.people.lead_artist.email);
	await open(page, `/schedule?view=person&zoom=month&from=${from}`);
	const bar = page.locator('[data-timeline]').getByRole('button', { name: /^Client review,/ }).first();
	await bar.focus();
	await page.keyboard.press('Enter');
	const change = page.getByRole('dialog', { name: /^Change: Client review/ });
	await change.getByRole('button', { name: 'Move the whole bar 1 day later' }).click();
	await change.getByRole('button', { name: 'Save' }).click();
	const consent = page.getByRole('dialog', { name: /^Before this changes/ });
	await expect(consent).toBeVisible();
	await page.waitForTimeout(300);
	await page.keyboard.press('Escape');
	await expect(consent).toHaveCount(0);
	await expect(bar).toBeFocused();
});

test('the incoming-call card on a phone is a strip on the bottom bar', async ({ page, request }) => {
	const rep = world.people.rep;
	await callingOn(request, rep.id);
	await fakeSoftphone(page);
	await page.setViewportSize(PHONE);
	await signInAs(page, rep.email);
	await open(page, '/sales/today');
	// The phone registers, then rings.
	await page.waitForFunction(() => typeof (window as unknown as { __ring?: unknown }).__ring === 'function');
	await expect.poll(async () => (await page.request.get(`${API}/api/health`)).ok()).toBe(true);
	await page.waitForTimeout(500);
	await page.evaluate(() => (window as unknown as { __ring: (s: string, n: string) => void }).__ring('CA-floating', '+919800000123'));
	const card = page.getByTestId('incoming-card');
	await expect(card).toBeVisible();
	const bar = await box(bottomBar(page), 'the bottom bar');
	const c = await box(card, 'the incoming card');
	expect(Math.abs(c.y + c.height - bar.y), 'it sits right on the bottom bar').toBeLessThanOrEqual(1);
	expect(c.width, 'a strip').toBeGreaterThanOrEqual((await innerWidth(page)) - 1);
	expect(await reachable(card.getByTestId('incoming-answer')), 'Answer').toBe(true);
	expect(await reachable(moreButton(page)), 'More').toBe(true);
});
