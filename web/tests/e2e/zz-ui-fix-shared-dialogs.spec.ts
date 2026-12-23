/** TEMPORARY (UI fixes on the shared components, 24 Dec): the rows of ux-dialogs.spec.ts the fixes touch, opened and shot at
 * 1366x768 and 390x844 into test-results/ui-fix-shared-dialogs, with its checks written to notes.txt. Fails at the end on
 * purpose so CI keeps the artifact. Removed before the branch's last commit. */
/**
 * Every dialog and side panel, opened (UI redesign spec Part 2, "Dialogs (44 places open one)",
 * and "Verification" item 2; plan Task V1; ruling R19). Written before the redesign: the
 * definition of done of Parts S and P. At 1366x768 and 390x844 each one is opened from the
 * fixture's data, the way a person opens it, and checked:
 * - it is fully inside the window;
 * - its main button is `reachable`;
 * - nothing of the page behind it is reachable (a modal dialog; a side panel beside the page is
 *   not modal from 1024 px, by design, so that check is for its phone sheet only);
 * - at 390 the bottom bar (`[data-bottom-bar]`) is there and not reachable (pages in the sidebar
 *   shell; the review room and a client keep the top bar and have no bottom bar);
 * - Escape closes it and the focus is back on the control that opened it.
 * - a side panel beside the page (1366): the sidebar is folded while it is open
 *   (`html[data-side-panel]`, ruling R8; its button reads "Open the sidebar"), and open again after.
 *
 * Slow: it runs only with `UX_WALK=1`. One test per (dialog, width), titled
 * `{family}: {key} at {width}`. Most fail until Parts S and P land (Settings' new addresses
 * 404, there is no bottom bar on a phone yet).
 *
 * Every file that opens a `<Dialog` or a `<SidePanel` (`grep -rln "<Dialog\|<SidePanel" web/src`,
 * 11 Dec 2026), and the row that covers it:
 *
 * | File | Row(s) |
 * |---|---|
 * | lib/review/ApproveDialog.svelte | review: approve |
 * | lib/review/SendDialog.svelte | review: send |
 * | lib/review/ShareDialog.svelte | review: share |
 * | lib/review/QcDialog.svelte | review: qc |
 * | lib/review/RoundsDialog.svelte | review: rounds |
 * | lib/review/RequestCard.svelte | review: request |
 * | lib/review/ItemStrip.svelte | review: item strip |
 * | lib/review/ReviewActions.svelte (its own "Give the comments to") | review: give comments |
 * | lib/review/RoundHistory.svelte (R19) | review: round not counted |
 * | routes/(app)/projects/[id]/versions/[vid]/+page.svelte (shortcuts, file facts) | review: keyboard shortcuts, file facts |
 * | lib/project/VersionList.svelte (SidePanel) | review: version panel |
 * | lib/studio/AssignDialog.svelte | planning: assign |
 * | lib/studio/NewDateDialog.svelte | planning: new date |
 * | lib/studio/ExtraRoundDialog.svelte | planning: extra round |
 * | lib/studio/NoteDialog.svelte | planning: note |
 * | lib/schedule/CrossingDialog.svelte | planning: crossing |
 * | lib/schedule/ConsentDialog.svelte | planning: consent |
 * | lib/schedule/ChangeDialog.svelte | planning: change |
 * | lib/schedule/ClashPicker.svelte | planning: clash |
 * | lib/said/ClientSaid.svelte | planning: client said |
 * | lib/studio/ProjectPage.svelte (Reopen review; SidePanel) | planning: reopen review, milestone panel |
 * | lib/studio/ProjectHeadPanel.svelte (SidePanel) | planning: people panel |
 * | routes/(app)/projects/[id]/history/+page.svelte | planning: export history |
 * | lib/admin/ProjectMedia.svelte (R19) | people and admin: project media |
 * | lib/admin/InviteDialog.svelte | people and admin: invite |
 * | lib/admin/EraseDialog.svelte | people and admin: erase |
 * | lib/admin/RedactNoteDialog.svelte | people and admin: redact |
 * | (role change: "Change role" in the row menu, new in Part 2) | people and admin: role change |
 * | lib/sales/people/MoveDialog.svelte | people and admin: move (the People list's "Move to…"); sales: move (the lead's) |
 * | lib/sales/people/PersonForm.svelte | people and admin: person form |
 * | routes/(app)/settings/(admin)/clients/+page.svelte (Add client) | people and admin: add client |
 * | lib/sales/google/BookMeeting.svelte | sales: book meeting |
 * | lib/sales/google/AddLink.svelte | sales: add link |
 * | lib/sales/lead/OnboardDialog.svelte | sales: onboard |
 * | lib/sales/day/CoverDialog.svelte | sales: cover |
 * | lib/sales/day/HandOverDialog.svelte | sales: hand over |
 * | lib/sales/day/RepTable.svelte (R19) | sales: rep settings |
 * | lib/sales/people/StatusSettings.svelte | sales: status edit, status delete |
 * | lib/sales/people/PersonHeader.svelte (R19) | sales: add number (its menu's "Add a number…"), correct number |
 * | routes/(app)/sales/people/[id]/+page.svelte (the outcome sheet; the Edit dialog, 16 Dec) | sales: outcome sheet (phone only: a laptop shows the form beside the page); sales: edit details |
 * | lib/upload/AddFiles.svelte | files: add files |
 * | lib/project/DeliveryList.svelte | files: delivery list |
 * | lib/work/PassOnDialog.svelte (R19) | files: pass on |
 * | lib/ui/ConfirmHost.svelte (the shared confirm) | shared: confirm |
 * | lib/ui/InlineEdit.svelte (its phone sheet) | shared: inline edit sheet (phone only: a laptop edits in place) |
 * | lib/ui/Dialog.svelte, lib/ui/SidePanel.svelte | the kit itself: every row above |
 * | lib/studio/guarded-close.svelte.ts | none: it names `<Dialog` in a comment; NoteDialog and NewDateDialog use it |
 * | routes/(app)/dev/ui-kit/+page.svelte, dev/ui-kit/Redesign.svelte | none: the kit's showcase (dev only; ui-kit.spec.ts opens its dialogs) |
 */
import { expect, test, type APIRequestContext, type Locator, type Page } from '@playwright/test';
import { reachable } from './reach';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';
import { appendFileSync, mkdirSync } from 'node:fs';
import nodePath from 'node:path';
const SHOTS = nodePath.resolve('test-results', 'ui-fix-shared-dialogs');
const shotName = (k: string, w: number) => `${k.replace(/[^a-z0-9]+/gi, '-')}-${w}`;
const KEEP = new Set(['erase', 'redact', 'project media', 'invite', 'person form', 'onboard', 'cover', 'status edit', 'rep settings', 'request', 'round not counted', 'crossing', 'delivery list', 'people panel', 'book meeting', 'move', 'pass on', 'role change', 'confirm', 'assign', 'note', 'add client']);
const PRESS = new Set(['erase', 'redact', 'project media', 'request', 'round not counted']);

// A control that is not there fails in 15 s, not at the test's end.
test.use({ baseURL: WEB, actionTimeout: 15_000 });
test.describe.configure({ timeout: 180_000 });

export const WIDTHS = [
	{ name: 'laptop', width: 1366, height: 768 },
	{ name: 'phone', width: 390, height: 844 }
] as const;
type WidthName = (typeof WIDTHS)[number]['name'];

// ---------------------------------------------------------------------------------------------
// Helpers to reach the data: the fixture's people and ids
// ---------------------------------------------------------------------------------------------

interface Ctx {
	page: Page;
	request: APIRequestContext;
	world: UxWorld;
	phone: boolean;
}

interface Review {
	project_id: string;
	milestone_id: string;
	version_id: string;
	lead: { user_id: string; email: string };
	client_lead: { user_id: string; email: string } | null;
}
interface MyWork {
	project: string;
	artist_email: string;
	fix: { comment: string; version: string; milestone: string };
	today: string;
}
interface SalesPeople {
	people: { id: string; name: string; company_id: string; owner_id: string | null; phone: string }[];
}
interface Seed {
	project_visible: string;
	lead_email: string;
	admin_email: string;
	client_email: string;
}

const review = (w: UxWorld) => w.fixtures.review as unknown as Review;
const myWork = (w: UxWorld) => w.fixtures.my_work as unknown as MyWork;
const seedOf = (w: UxWorld) => w.fixtures.seed as unknown as Seed;
/** The lead page's own "…" (its header names the person). */
async function leadMenu(page: Page, item: string): Promise<Locator> {
	const name = (await page.getByRole('heading', { level: 1 }).first().innerText()).trim();
	return fromMenu(page, page, name, item);
}

/** An entry of the lead's first number's menu ("Options for +91…"). */
async function numberMenu(page: Page, item: string): Promise<Locator> {
	const menu = page.getByRole('button', { name: /^Options for \+/ }).first();
	await menu.click();
	await page.getByRole('menuitem', { name: item }).click();
	return menu;
}

/** A 1x1 PNG: enough for "Add files" to open its sheet. */
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

/** Open a page; it must answer (an old address that 404s fails here, saying so). */
async function go(page: Page, path: string) {
	const res = await page.goto(path);
	expect(res?.status() ?? 0, `${path} answers (not Not found)`).toBeLessThan(400);
	await page.locator('html[data-hydrated]').waitFor();
	// Late data moves the layout: a press before it settles can land on another control.
	await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
}

/** A review in the given state (`POST /api/test/review-fixture`), added beside the world. */
async function reviewIn(request: APIRequestContext, body: Record<string, unknown>): Promise<Review> {
	const res = await request.post(`${API}/api/test/review-fixture`, { data: { kind: 'image', ...body } });
	expect(res.ok(), `review fixture ${JSON.stringify(body)}: ${await res.text()}`).toBeTruthy();
	return res.json();
}

/** A new draft version on the fix's milestone of SCH-A, made by Meera, with one ready picture. */
async function draftWithPicture(c: Ctx, media = true): Promise<string> {
	const f = myWork(c.world);
	await signInAs(c.page, f.artist_email);
	const shared = (await (await c.page.request.get(`/api/projects/${f.project}/versions/${f.fix.version}`)).json()) as { milestone_id: string };
	const made = await c.page.request.post(`/api/projects/${f.project}/versions`, { data: { milestone_id: shared.milestone_id, kind: 'review' } });
	expect(made.status(), await made.text()).toBe(201);
	const draft = ((await made.json()) as { id: string }).id;
	if (media) {
		const file = await c.page.request.post('/api/test/media-fixture', {
			data: { project_id: f.project, version_id: draft, fixture: 'image', slot_name: 'Still 07' }
		});
		expect(file.ok(), await file.text()).toBeTruthy();
	}
	return draft;
}

/** Open an entry of a "…" menu ("More for {name}") and return the menu's button (focus returns there). */
async function fromMenu(page: Page, scope: Page | Locator, menu: string | RegExp, item: string | RegExp): Promise<Locator> {
	const button = scope.getByRole('button', { name: typeof menu === 'string' ? `More for ${menu}` : menu, exact: typeof menu === 'string' }).first();
	await button.click();
	await page.getByRole('menuitem', { name: item }).click();
	return button;
}

/** Press a control and return it. */
async function press(l: Locator): Promise<Locator> {
	await l.click();
	return l;
}

/** One of Home's "Needs you" rows: its own button, else its "…" menu. */
async function homeAction(page: Page, kind: string, label: string | RegExp): Promise<Locator> {
	const needs = page.getByTestId('needs-you');
	const more = needs.getByRole('button', { name: /^Show \d+ more$/ });
	if (await more.isVisible()) await more.click();
	const row = needs.locator(`[data-testid="thing"][data-kind="${kind}"]`).first();
	const name = typeof label === 'string' ? new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`) : label;
	const own = row.getByRole('button', { name }).or(row.getByRole('link', { name }));
	if ((await own.count()) > 0) return press(own.first());
	return fromMenu(page, row, /^More for /, name);
}

/** The schedule from three days before the world's today, a month at a glance. */
async function schedule(c: Ctx, view: 'person' | 'project') {
	const today = c.world.today;
	const [y, m, d] = today.split('-').map(Number);
	const from = new Date(Date.UTC(y, m - 1, d - 3)).toISOString().slice(0, 10);
	await signInAs(c.page, c.world.people.lead_artist.email);
	await go(c.page, `/schedule?view=${view}&zoom=month&from=${from}`);
}

/**
 * A bar's change dialog, opened from the keyboard. From 768 px it is the bar on the timeline; on a
 * phone the Schedule is a list (D13) whose items open the same dialog, so the item is pressed
 * (its name is "Layout review, Lumen film, 7-11 Dec ...", the bar's is "Layout review, review of
 * Lumen film, ..."): `names` gives both.
 */
async function changeBar(c: Ctx, names: { bar: RegExp; item: RegExp }): Promise<Locator> {
	const where = c.phone ? c.page.locator('[data-schedule-list]') : c.page.locator('[data-timeline]');
	const bar = where.getByRole('button', { name: c.phone ? names.item : names.bar }).first();
	await bar.focus();
	await c.page.keyboard.press('Enter');
	return bar;
}

/** The project page's header button that records what the client said (renamed in Part 2). */
const recordAnswer = (page: Page) =>
	page.locator('header').getByRole('button', { name: /^(Record the client's answer|Client said…)$/ }).first();

const dialogNamed = (name: string | RegExp) => (page: Page) => page.getByRole('dialog', { name });
const sidePanel = (page: Page) => page.getByTestId('side-panel');

// ---------------------------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------------------------

export interface DialogRow {
	family: 'review' | 'planning' | 'people and admin' | 'sales' | 'files' | 'shared';
	key: string;
	/** The component (and R19 when the spec's families do not name it). */
	file: string;
	/** Who opens it. */
	who: string;
	/** Where (the new address). */
	where: string;
	/** The page's shell: the sidebar (a bottom bar on a phone) or the kept top bar (review room, client). */
	shell: 'sidebar' | 'top';
	/** A side panel: beside the page (not modal) from 1024 px, a sheet below. */
	panel?: boolean;
	/** A side panel that opens over the page: the page keeps its shape and stays usable. */
	over?: boolean;
	/** The main button's name (for the reader; `main` finds it). */
	mainName: string;
	/** Sets up, signs in, opens; returns the control focus must return to (null: opened by its address). */
	open: (c: Ctx) => Promise<Locator | null>;
	dialog: (page: Page) => Locator;
	main: (d: Locator) => Locator;
	/** A width at which it does not exist, and why. */
	skip?: Partial<Record<WidthName, string>>;
}

export const DIALOGS: DialogRow[] = [
	// ---- review ----
	{
		family: 'review',
		key: 'approve',
		file: 'lib/review/ApproveDialog.svelte',
		who: "the review fixture's client lead",
		where: '/projects/{review}/versions/{vid} (review room)',
		shell: 'top',
		mainName: 'Approve… (approve-confirm)',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, f.client_lead!.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			return fromMenu(c.page, c.page.getByTestId('review-actions'), 'Review', 'Approve this version');
		},
		dialog: dialogNamed(/^Approve /),
		main: (d) => d.getByTestId('approve-confirm')
	},
	{
		family: 'review',
		key: 'send',
		file: 'lib/review/SendDialog.svelte',
		who: 'a client lead with drafts (review fixture "drafts")',
		where: '/projects/{p}/versions/{vid} (review room)',
		shell: 'top',
		mainName: 'Send (send-confirm)',
		open: async (c) => {
			const f = await reviewIn(c.request, { state: 'drafts' });
			await signInAs(c.page, f.client_lead!.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			return press(c.page.getByTestId('send-feedback'));
		},
		dialog: dialogNamed(/^Send .* to the studio\?$/),
		main: (d) => d.getByTestId('send-confirm')
	},
	{
		family: 'review',
		key: 'share',
		file: 'lib/review/ShareDialog.svelte',
		who: 'Lead Artist (Lena)',
		where: "/projects/{SCH-A}/versions?open={draft} (a draft's panel)",
		shell: 'sidebar',
		mainName: 'Share (share-confirm)',
		open: async (c) => {
			const draft = await draftWithPicture(c);
			await signInAs(c.page, c.world.people.lead_artist.email);
			await go(c.page, `/projects/${myWork(c.world).project}/versions?open=${draft}`);
			return press(c.page.getByTestId('share-button'));
		},
		dialog: dialogNamed(/^Share /),
		main: (d) => d.getByTestId('share-confirm')
	},
	{
		family: 'review',
		key: 'qc',
		file: 'lib/review/QcDialog.svelte',
		who: 'Meera (Artist (limited)), on her own draft',
		where: '/projects/{SCH-A}/versions/{draft} (review room)',
		shell: 'top',
		mainName: 'Send for QC (qc-submit)',
		open: async (c) => {
			const draft = await draftWithPicture(c);
			await go(c.page, `/projects/${myWork(c.world).project}/versions/${draft}`);
			return press(c.page.getByTestId('ask-qc'));
		},
		dialog: dialogNamed('Send for QC'),
		main: (d) => d.getByTestId('qc-submit')
	},
	{
		family: 'review',
		key: 'rounds',
		file: 'lib/review/RoundsDialog.svelte',
		who: "the review fixture's Lead",
		where: '/projects/{review}/versions/{vid} (review room), "…" > Review rounds',
		shell: 'top',
		mainName: 'Close',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			const menu = c.page.getByTestId('room-menu');
			await menu.click();
			await c.page.getByRole('menuitem', { name: 'Review rounds' }).click();
			return menu;
		},
		dialog: dialogNamed('Review rounds'),
		main: (d) => d.getByRole('button', { name: 'Close', exact: true })
	},
	{
		family: 'review',
		key: 'round not counted',
		file: 'lib/review/RoundHistory.svelte (R19)',
		who: 'the Lead of a review with a recorded round',
		where: '/projects/{p}?open=rounds (the rounds panel)',
		shell: 'sidebar',
		mainName: 'Mark not counted',
		open: async (c) => {
			const f = await reviewIn(c.request, { state: 'recorded', no_client_login: true });
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}?open=rounds`);
			return press(c.page.getByRole('button', { name: /Mark not counted/ }).first());
		},
		dialog: dialogNamed('Mark this round not counted?'),
		main: (d) => d.getByRole('button', { name: 'Mark not counted' })
	},
	{
		family: 'review',
		key: 'request',
		file: 'lib/review/RequestCard.svelte',
		who: 'the Lead of a review with an extra round asked for',
		where: '/projects/{p}/versions/{vid} (review room), the request card',
		shell: 'top',
		mainName: 'Decline',
		open: async (c) => {
			const f = await reviewIn(c.request, { state: 'extra_pending' });
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			return press(c.page.getByTestId('request-card').getByRole('button', { name: 'Decline' }));
		},
		dialog: dialogNamed('Decline the extra round?'),
		main: (d) => d.getByRole('button', { name: 'Decline' })
	},
	{
		family: 'review',
		key: 'item strip',
		file: 'lib/review/ItemStrip.svelte',
		who: 'the Lead of a review with twelve items (the strip offers "all items" from twelve)',
		where: '/projects/{p}/versions/{vid} (review room), "1 of 12"',
		shell: 'top',
		mainName: 'Close',
		open: async (c) => {
			const f = await reviewIn(c.request, { state: 'shared', items: 12 });
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			return press(c.page.getByTestId('open-grid'));
		},
		dialog: dialogNamed('All items'),
		main: (d) => d.getByRole('button', { name: 'Close', exact: true })
	},
	{
		family: 'review',
		key: 'give comments',
		file: 'lib/review/ReviewActions.svelte',
		who: "the review fixture's Lead",
		where: '/projects/{review}/versions/{vid} (review room)',
		shell: 'top',
		mainName: 'Give them to me',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			return press(c.page.getByTestId('give-all'));
		},
		dialog: dialogNamed('Give the comments to'),
		main: (d) => d.getByRole('button', { name: 'Give them to me' })
	},
	{
		family: 'review',
		key: 'keyboard shortcuts',
		file: 'routes/(app)/projects/[id]/versions/[vid]/+page.svelte',
		who: "the review fixture's Lead",
		where: '/projects/{review}/versions/{vid} (review room), "…" > Keyboard shortcuts',
		shell: 'top',
		mainName: 'Close',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			const menu = c.page.getByTestId('room-menu');
			await menu.click();
			await c.page.getByRole('menuitem', { name: 'Keyboard shortcuts' }).click();
			return menu;
		},
		dialog: dialogNamed('Keyboard shortcuts'),
		main: (d) => d.getByRole('button', { name: 'Close', exact: true })
	},
	{
		family: 'review',
		key: 'file facts',
		file: 'routes/(app)/projects/[id]/versions/[vid]/+page.svelte',
		who: "the review fixture's Lead",
		where: '/projects/{review}/versions/{vid} (review room), "…" > About this file',
		shell: 'top',
		mainName: 'Close',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}/versions/${f.version_id}`);
			const menu = c.page.getByTestId('room-menu');
			await menu.click();
			await c.page.getByRole('menuitem', { name: 'About this file' }).click();
			return menu;
		},
		dialog: (page) => page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Close', exact: true }) }).last(),
		main: (d) => d.getByRole('button', { name: 'Close', exact: true })
	},
	{
		family: 'review',
		key: 'version panel',
		file: 'lib/project/VersionList.svelte (SidePanel)',
		who: 'Lead Artist (Lena)',
		where: "/projects/{SCH-A}/versions?open={draft} (a version with files opens by its address)",
		shell: 'sidebar',
		panel: true,
		mainName: 'Share with client (share-button)',
		open: async (c) => {
			const draft = await draftWithPicture(c);
			await signInAs(c.page, c.world.people.lead_artist.email);
			await go(c.page, `/projects/${myWork(c.world).project}/versions?open=${draft}`);
			return null;
		},
		dialog: sidePanel,
		main: (d) => d.getByTestId('share-button')
	},

	// ---- planning ----
	{
		family: 'planning',
		key: 'assign',
		file: 'lib/studio/AssignDialog.svelte',
		who: 'Admin',
		where: '/ (Home), "Assign N comments"',
		shell: 'sidebar',
		mainName: 'Give them (give-all)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/');
			return homeAction(c.page, 'unassigned_feedback', /^Assign \d+ comment/);
		},
		dialog: dialogNamed(/^Assign \d+ comment/),
		main: (d) => d.getByTestId('give-all')
	},
	{
		family: 'planning',
		key: 'new date',
		file: 'lib/studio/NewDateDialog.svelte',
		who: 'Admin',
		where: '/ (Home), a late row\'s "Ask for a new date"',
		shell: 'sidebar',
		mainName: 'its submit button',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/');
			return homeAction(c.page, 'late_work', 'Ask for a new date');
		},
		dialog: (page) => page.locator('[role="dialog"].new-date'),
		main: (d) => d.locator('button[type="submit"]')
	},
	{
		family: 'planning',
		key: 'extra round',
		file: 'lib/studio/ExtraRoundDialog.svelte',
		who: 'Admin',
		where: '/ (Home), an extra round\'s "Answer"',
		shell: 'sidebar',
		mainName: 'Accept extra round',
		open: async (c) => {
			await reviewIn(c.request, { state: 'extra_pending' });
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/');
			return homeAction(c.page, 'extra_round', 'Answer');
		},
		dialog: dialogNamed(/^Extra round /),
		main: (d) => d.getByRole('button', { name: 'Accept extra round' })
	},
	{
		family: 'planning',
		key: 'note',
		file: 'lib/studio/NoteDialog.svelte',
		who: 'Admin',
		where: '/ (Home), a late row\'s "Write the reason"',
		shell: 'sidebar',
		mainName: 'Save note',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/');
			return homeAction(c.page, 'late_work', 'Write the reason');
		},
		dialog: dialogNamed('Why is it late?'),
		main: (d) => d.getByRole('button', { name: 'Save note' })
	},
	{
		family: 'planning',
		key: 'crossing',
		file: 'lib/schedule/CrossingDialog.svelte',
		who: 'Lead Artist (Lena)',
		where: "/schedule (by project), Lumen film's Layout review's end moved past its client date (after the plan's consent)",
		shell: 'sidebar',
		mainName: 'Ask the client',
		open: async (c) => {
			await schedule(c, 'project');
			const bar = await changeBar(c, { bar: /^Layout review, review of Lumen film,/, item: /^Layout review, Lumen film,/ });
			const change = c.page.getByRole('dialog', { name: /^Change: Layout review/ });
			await change.getByRole('button', { name: 'Move the end 1 week later' }).click();
			await change.getByRole('button', { name: 'Save' }).click();
			// In the world, Lumen film's plan waits for the client: that is asked first.
			const consent = c.page.getByRole('dialog', { name: /^Before this changes/ });
			const first = await Promise.race([
				consent.waitFor().then(() => 'consent'),
				c.page.getByRole('dialog', { name: 'Past the client date' }).waitFor().then(() => 'crossing')
			]);
			if (first === 'consent') await consent.getByRole('button', { name: /^Confirm/ }).click();
			return bar;
		},
		dialog: dialogNamed('Past the client date'),
		main: (d) => d.getByRole('button', { name: 'Ask the client' })
	},
	{
		family: 'planning',
		key: 'consent',
		file: 'lib/schedule/ConsentDialog.svelte',
		who: 'Lead Artist (Lena)',
		where: "/schedule (by person), a bar of a plan waiting for the client moved a day",
		shell: 'sidebar',
		mainName: 'Confirm',
		open: async (c) => {
			await schedule(c, 'person');
			const bar = await changeBar(c, { bar: /^Client review,/, item: /^Client review,/ });
			const change = c.page.getByRole('dialog', { name: /^Change: Client review/ });
			await change.getByRole('button', { name: 'Move the whole bar 1 day later' }).click();
			await change.getByRole('button', { name: 'Save' }).click();
			return bar;
		},
		dialog: dialogNamed(/^Before this changes/),
		main: (d) => d.getByRole('button', { name: /^Confirm/ })
	},
	{
		family: 'planning',
		key: 'change',
		file: 'lib/schedule/ChangeDialog.svelte',
		who: 'Lead Artist (Lena)',
		where: "/schedule (by person), Storyboard's bar, Enter",
		shell: 'sidebar',
		mainName: 'Save',
		open: async (c) => {
			await schedule(c, 'person');
			return changeBar(c, { bar: /^Storyboard,/, item: /^Storyboard,/ });
		},
		dialog: dialogNamed(/^Change: Storyboard/),
		main: (d) => d.getByRole('button', { name: 'Save' })
	},
	{
		family: 'planning',
		key: 'clash',
		file: 'lib/schedule/ClashPicker.svelte',
		who: 'Lead Artist (Lena)',
		where: '/schedule (by person), the double-booking row\'s "Reassign"',
		shell: 'sidebar',
		mainName: 'Give the job (give-job)',
		open: async (c) => {
			await schedule(c, 'person');
			// "Reassign" since 16 Dec (UX 2.1; was "Give a job away", before that "Fix").
			return press(c.page.getByTestId('clash-row').first().getByRole('button', { name: /^Reassign/ }).first());
		},
		dialog: (page) => page.getByRole('dialog').filter({ has: page.getByTestId('clash-jobs') }),
		main: (d) => d.getByTestId('give-job').first()
	},
	{
		family: 'planning',
		key: 'client said',
		file: 'lib/said/ClientSaid.svelte',
		who: 'Admin',
		where: "/projects/{Alpha} (a date change waits for the client), \"Record the client's answer\"",
		shell: 'sidebar',
		mainName: 'Record (said-record)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, `/projects/${c.world.detail.client_project}`);
			return press(recordAnswer(c.page));
		},
		dialog: (page) => page.locator('[role="dialog"].said'),
		main: (d) => d.getByTestId('said-record')
	},
	{
		family: 'planning',
		key: 'reopen review',
		file: 'lib/studio/ProjectPage.svelte',
		who: 'the Lead of an approved review',
		where: '/projects/{p}, the review milestone\'s "…" > Reopen review',
		shell: 'sidebar',
		mainName: 'Reopen review',
		open: async (c) => {
			const f = await reviewIn(c.request, { state: 'approved' });
			await signInAs(c.page, f.lead.email);
			await go(c.page, `/projects/${f.project_id}`);
			const row = c.page.locator('[data-testid="milestone"][data-name="Review fixture"]');
			return fromMenu(c.page, row, 'Review fixture', 'Reopen review');
		},
		dialog: dialogNamed(/^Reopen the review of /),
		main: (d) => d.getByRole('button', { name: 'Reopen review' })
	},
	{
		family: 'planning',
		key: 'milestone panel',
		file: 'lib/studio/ProjectPage.svelte (SidePanel)',
		who: 'Lead Artist (Lena)',
		where: '/projects/{SCH-A}, Modelling\'s "Tasks and details" (over the page since 18 Dec)',
		shell: 'sidebar',
		over: true,
		mainName: 'Add task',
		open: async (c) => {
			await signInAs(c.page, c.world.people.lead_artist.email);
			await go(c.page, `/projects/${c.world.detail.project}`);
			return press(c.page.locator('[data-testid="milestone"][data-name="Modelling"]').getByTestId('open-milestone'));
		},
		dialog: sidePanel,
		main: (d) => d.getByRole('button', { name: 'Add task' })
	},
	{
		family: 'planning',
		key: 'people panel',
		file: 'lib/studio/PeoplePanel.svelte (Invite someone)',
		who: 'Lead Artist (Lena)',
		where: '/projects/{SCH-A}/files, the Team tab (was People), "Invite someone"',
		shell: 'sidebar',
		mainName: 'Send invitation',
		open: async (c) => {
			await signInAs(c.page, c.world.people.lead_artist.email);
			await go(c.page, `/projects/${c.world.detail.project}/files`);
			// The Team is a page since the 13 Dec screen review; inviting is its dialog.
			await c.page.getByRole('navigation', { name: 'Project pages' }).getByRole('link', { name: 'Team' }).click();
			await c.page.waitForURL(/\/people$/);
			await c.page.locator('html[data-hydrated]').waitFor();
			return press(c.page.getByRole('button', { name: 'Invite someone' }));
		},
		dialog: dialogNamed(/^Invite someone to /),
		main: (d) => d.getByRole('button', { name: 'Send invitation' })
	},
	{
		family: 'planning',
		key: 'export history',
		file: 'routes/(app)/projects/[id]/history/+page.svelte',
		who: 'Admin',
		where: '/projects/{SCH-A}/history, "…" > Export the history',
		shell: 'sidebar',
		mainName: 'Close',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, `/projects/${c.world.detail.project}/history`);
			// The project's head ("header.ph") holds the page's "…".
			return fromMenu(c.page, c.page.locator('header.ph'), /^More for /, 'Export the history');
		},
		dialog: dialogNamed('Export the history'),
		main: (d) => d.getByRole('button', { name: 'Close', exact: true })
	},

	// ---- people and admin ----
	{
		family: 'people and admin',
		key: 'project media',
		file: 'lib/admin/ProjectMedia.svelte (R19)',
		who: 'Admin',
		where: '/projects/{review} once archived, "Delete this project\'s media"',
		shell: 'sidebar',
		mainName: 'Delete… (danger)',
		open: async (c) => {
			const f = review(c.world);
			await signInAs(c.page, c.world.people.admin.email);
			const archived = await c.page.request.post(`/api/projects/${f.project_id}/archive`);
			expect(archived.ok(), await archived.text()).toBeTruthy();
			await go(c.page, `/projects/${f.project_id}`);
			return press(c.page.getByRole('button', { name: "Delete this project's media" }));
		},
		dialog: dialogNamed(/^Delete the media of /),
		main: (d) => d.locator('button[type="submit"]')
	},
	{
		family: 'people and admin',
		key: 'invite',
		file: 'lib/admin/InviteDialog.svelte',
		who: 'Admin',
		where: '/settings/people, "Invite"',
		shell: 'sidebar',
		mainName: 'Send invitation',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/settings/people');
			return press(c.page.getByRole('button', { name: 'Invite', exact: true }));
		},
		dialog: dialogNamed('Invite someone'),
		main: (d) => d.getByRole('button', { name: 'Send invitation' })
	},
	{
		family: 'people and admin',
		key: 'erase',
		file: 'lib/admin/EraseDialog.svelte',
		who: 'Admin',
		where: "/settings/people/{Meera}/data, \"Erase their data…\"",
		shell: 'sidebar',
		mainName: 'Erase… (danger)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, `/settings/people/${c.world.detail.studio_person}/data`);
			return press(c.page.getByTestId('erase-person'));
		},
		dialog: dialogNamed(/^Erase .*data\?$/),
		main: (d) => d.locator('button[type="submit"]')
	},
	{
		family: 'people and admin',
		key: 'redact',
		file: 'lib/admin/RedactNoteDialog.svelte',
		who: 'Admin',
		where: "/settings/people/{Riya}/data after her erasure, \"Remove this note…\"",
		shell: 'sidebar',
		mainName: 'Remove note',
		open: async (c) => {
			const s = seedOf(c.world);
			// A recorded decision whose note names Riya (privacy.spec.ts), then her erasure.
			const f = await c.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: s.project_visible, state: 'sent' } });
			expect(f.ok(), await f.text()).toBeTruthy();
			await signInAs(c.page, s.lead_email);
			await go(c.page, `/projects/${s.project_visible}`);
			await recordAnswer(c.page).click();
			const said = c.page.locator('[role="dialog"].said');
			await expect(said.getByText('What did they say?')).toBeVisible();
			await said.getByRole('radio', { name: /^Yes to the plan/ }).check();
			await said.getByRole('radio', { name: 'Call' }).check();
			await said.getByLabel('Note for the record').fill('Riya agreed on the Monday call.');
			await said.getByTestId('said-record').click();
			await expect(said).toBeHidden();
			await signInAs(c.page, c.world.people.admin.email);
			const riya = c.world.people.client.id;
			const erased = await c.page.request.post(`/api/admin/people/${riya}/erase`, {
				data: { confirm_name: 'Riya', reason: 'Asked by email', redact_notes: [] }
			});
			expect(erased.status()).toBe(204);
			await go(c.page, `/settings/people/${riya}/data`);
			return press(c.page.getByTestId('all-notes').getByTestId('remove-note').first());
		},
		dialog: dialogNamed('Remove this note?'),
		main: (d) => d.getByRole('button', { name: 'Remove note' })
	},
	{
		family: 'people and admin',
		key: 'role change',
		file: '(new in Part 2: "Change role" in the row menu of Settings > People)',
		who: 'Admin',
		where: '/settings/people, Meera\'s "…" > Change role',
		shell: 'sidebar',
		mainName: 'Change role',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/settings/people');
			return fromMenu(c.page, c.page.getByTestId('person-row').filter({ hasText: 'Meera' }), 'Meera', 'Change role');
		},
		dialog: dialogNamed(/role/i),
		main: (d) => d.getByRole('button', { name: /^(Change role|Make )/ })
	},
	{
		family: 'people and admin',
		key: 'move',
		file: 'lib/sales/people/MoveDialog.svelte',
		who: 'Sales manager',
		// Leads is a table since 13 Dec (its bulk "Change rep" is not this dialog): the lead page's
		// "…" menu opens it.
		where: 'a lead\'s page, "…" > "Move to…"',
		shell: 'sidebar',
		mainName: 'Move (move-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/sales/people');
			// A table at 1366, two-line rows on a phone.
			await c.page.locator('[data-testid="table-row"], [data-testid="person-row"]').first().getByRole('link').first().click();
			await c.page.waitForURL(/\/sales\/people\/[0-9a-f-]{36}/);
			await c.page.locator('html[data-hydrated]').waitFor();
			return fromMenu(c.page, c.page.locator('main'), /^More for /, 'Move to…');
		},
		dialog: (page) => page.getByRole('dialog').filter({ has: page.getByTestId('move-save') }),
		main: (d) => d.getByTestId('move-save')
	},
	{
		family: 'people and admin',
		key: 'person form',
		file: 'lib/sales/people/PersonForm.svelte',
		who: 'Sales manager',
		where: '/sales/people, "Add lead"',
		shell: 'sidebar',
		mainName: 'Add lead (new-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/sales/people');
			return press(c.page.getByTestId('add-person'));
		},
		dialog: dialogNamed('Add a lead'),
		main: (d) => d.getByTestId('new-save')
	},
	{
		family: 'people and admin',
		key: 'add client',
		file: 'routes/(app)/settings/(admin)/clients/+page.svelte',
		who: 'Admin',
		where: '/settings/clients, "Add company"',
		shell: 'sidebar',
		mainName: 'Add company',
		open: async (c) => {
			await signInAs(c.page, c.world.people.admin.email);
			await go(c.page, '/settings/clients');
			return press(c.page.getByRole('button', { name: 'Add company', exact: true }).first());
		},
		dialog: dialogNamed('Add a company'),
		main: (d) => d.locator('button[type="submit"]')
	},
	// ---- sales ----
	{
		family: 'sales',
		key: 'book meeting',
		file: 'lib/sales/google/BookMeeting.svelte',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, "…" > Book meeting',
		shell: 'sidebar',
		mainName: 'Book (meeting-book), or Connect Google while the rep has not connected',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return leadMenu(c.page, 'Book meeting');
		},
		dialog: dialogNamed(/^(Book a meeting|Meeting booked)$/),
		main: (d) => d.getByTestId('meeting-book').or(d.getByTestId('connect-google-button')).or(d.getByTestId('reconnect-google'))
	},
	{
		family: 'sales',
		key: 'add link',
		file: 'lib/sales/google/AddLink.svelte',
		who: 'Sales manager',
		// Also under a message on the lead page's Email, which needs Google connected.
		where: '/settings/sales/email, "Add a template" > Add link',
		shell: 'sidebar',
		mainName: 'Add link (link-add)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/settings/sales/email');
			await c.page.getByTestId('email-add').click();
			return press(c.page.getByTestId('add-link'));
		},
		dialog: dialogNamed('Add a link'),
		main: (d) => d.getByTestId('link-add')
	},
	{
		family: 'sales',
		key: 'onboard',
		file: 'lib/sales/lead/OnboardDialog.svelte',
		who: 'Sales manager',
		where: '/companies/{Tidal Watches} once a person had the discovery call, "Mark onboarded"',
		shell: 'sidebar',
		mainName: 'Mark onboarded',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			const person = (c.world.fixtures.sales as unknown as SalesPeople).people.find((p) => p.company_id === c.world.detail.sales_company)!;
			const set = await c.page.request.post(`/api/sales/people/${person.id}/status`, { data: { code: 'DC' } });
			expect(set.ok(), await set.text()).toBeTruthy();
			await go(c.page, `/companies/${c.world.detail.sales_company}`);
			return press(c.page.getByTestId('onboard-button'));
		},
		dialog: dialogNamed(/^Mark .* onboarded$/),
		main: (d) => d.getByRole('button', { name: 'Mark onboarded' })
	},
	{
		family: 'sales',
		key: 'cover',
		file: 'lib/sales/day/CoverDialog.svelte',
		who: 'Sales manager',
		where: '/sales/team, Ravi Rep\'s "…" > Cover for leave',
		shell: 'sidebar',
		mainName: 'Start cover (cover-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/sales/team');
			return fromMenu(c.page, c.page, 'Ravi Rep', 'Cover for leave');
		},
		dialog: dialogNamed('Cover for Ravi Rep'),
		main: (d) => d.getByTestId('cover-save')
	},
	{
		family: 'sales',
		key: 'hand over',
		file: 'lib/sales/day/HandOverDialog.svelte',
		who: 'Sales manager',
		where: '/sales/team, Ravi Rep\'s "…" > Move their leads to…',
		shell: 'sidebar',
		mainName: 'Move their leads (hand-over-confirm)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/sales/team');
			return fromMenu(c.page, c.page, 'Ravi Rep', 'Move their leads to…');
		},
		dialog: dialogNamed("Move Ravi Rep's leads"),
		main: (d) => d.getByTestId('hand-over-confirm')
	},
	{
		family: 'sales',
		key: 'rep settings',
		file: 'lib/sales/day/RepTable.svelte (R19)',
		who: 'Sales manager',
		// UX 7.7: a rep's set-up is on Sales team (was The day).
		where: '/settings/sales/team, Ravi Rep\'s "…" > Change their day…',
		shell: 'sidebar',
		mainName: 'Save (rep-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/settings/sales/team');
			return fromMenu(c.page, c.page.getByTestId('team-settings'), 'Ravi Rep', 'Change their day…');
		},
		dialog: dialogNamed("Ravi Rep's day"),
		main: (d) => d.getByTestId('rep-save')
	},
	{
		family: 'sales',
		key: 'status edit',
		file: 'lib/sales/people/StatusSettings.svelte',
		who: 'Sales manager',
		where: '/settings/sales/statuses, Not contactable\'s "…" > Edit…',
		shell: 'sidebar',
		mainName: 'Done (status-panel-done)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/settings/sales/statuses');
			return fromMenu(c.page, c.page, 'Not contactable', 'Edit…');
		},
		dialog: dialogNamed('Edit Not contactable'),
		main: (d) => d.getByTestId('status-panel-done')
	},
	{
		family: 'sales',
		key: 'status delete',
		file: 'lib/sales/people/StatusSettings.svelte',
		who: 'Sales manager',
		where: '/settings/sales/statuses, Not contactable\'s "…" > Delete…',
		shell: 'sidebar',
		mainName: 'Delete (status-delete-confirm)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, '/settings/sales/statuses');
			return fromMenu(c.page, c.page, 'Not contactable', 'Delete…');
		},
		dialog: dialogNamed('Delete Not contactable?'),
		main: (d) => d.getByTestId('status-delete-confirm')
	},
	{
		family: 'sales',
		key: 'move',
		file: 'lib/sales/people/MoveDialog.svelte',
		who: 'Sales manager',
		where: '/sales/people/{lead}, "…" > Move to…',
		shell: 'sidebar',
		mainName: 'Move (move-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return leadMenu(c.page, 'Move to…');
		},
		dialog: (page) => page.getByRole('dialog', { name: /^Move / }),
		main: (d) => d.getByTestId('move-save')
	},
	{
		family: 'sales',
		key: 'add number',
		file: 'lib/sales/people/PersonHeader.svelte (R19)',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, the number\'s menu > Add a number…',
		shell: 'sidebar',
		mainName: 'Add number (add-number-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return numberMenu(c.page, 'Add a number…');
		},
		dialog: dialogNamed('Add a number'),
		main: (d) => d.getByTestId('add-number-save')
	},
	{
		family: 'sales',
		key: 'edit details',
		file: 'routes/(app)/sales/people/[id]/+page.svelte (the Edit dialog, 16 Dec)',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, the brief\'s Edit',
		shell: 'sidebar',
		mainName: 'Save details',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return press(c.page.getByTestId('person-edit'));
		},
		dialog: dialogNamed(/^Edit /),
		main: (d) => d.getByTestId('edit-save')
	},
	{
		family: 'sales',
		key: 'correct number',
		file: 'lib/sales/people/PersonHeader.svelte (R19)',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, the number\'s menu > Correct the number…',
		shell: 'sidebar',
		mainName: 'Save number (correct-number-save)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return numberMenu(c.page, 'Correct the number…');
		},
		dialog: dialogNamed('Correct the number'),
		main: (d) => d.getByTestId('correct-number-save')
	},
	{
		family: 'sales',
		key: 'outcome sheet',
		file: 'routes/(app)/sales/people/[id]/+page.svelte',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, "Log an outcome"',
		shell: 'sidebar',
		mainName: 'Save and next (wrapup-save)',
		skip: { laptop: 'from 768 px the outcome form sits beside the page, not in a dialog' },
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return press(c.page.getByTestId('log-outcome').first());
		},
		dialog: dialogNamed(/^Outcome for /),
		main: (d) => d.getByTestId('wrapup-save').first()
	},

	// ---- files ----
	{
		family: 'files',
		key: 'add files',
		file: 'lib/upload/AddFiles.svelte',
		who: 'Lead Artist (Lena)',
		where: '/projects/{SCH-A}, a milestone\'s "Add files", a picture chosen',
		shell: 'sidebar',
		mainName: 'Start (add-files-start)',
		open: async (c) => {
			await signInAs(c.page, c.world.people.lead_artist.email);
			await go(c.page, `/projects/${c.world.detail.project}`);
			// The sheet opens once files are chosen.
			const button = c.page.getByTestId('add-files').first();
			const chooser = c.page.waitForEvent('filechooser');
			await button.click();
			await (await chooser).setFiles({ name: 'still-07.png', mimeType: 'image/png', buffer: PNG });
			return button;
		},
		dialog: dialogNamed(/^(Add to |Replace )/),
		main: (d) => d.getByTestId('add-files-start')
	},
	{
		family: 'files',
		key: 'delivery list',
		file: 'lib/project/DeliveryList.svelte',
		who: 'Lead Artist (Lena)',
		where: '/projects/{KES-1}/files, a delivered final\'s "Take back"',
		shell: 'sidebar',
		mainName: 'Take back from the client',
		open: async (c) => {
			const s = seedOf(c.world);
			const res = await c.request.post(`${API}/api/test/decisions-fixture`, { data: { project_id: s.project_visible, state: 'released_final' } });
			expect(res.ok(), await res.text()).toBeTruthy();
			await signInAs(c.page, s.lead_email);
			await go(c.page, `/projects/${s.project_visible}/files`);
			return press(c.page.getByTestId('final-version').first().getByRole('button', { name: /Take back/ }));
		},
		dialog: dialogNamed(/^Take Final \d+ back from the client\?$/),
		main: (d) => d.getByRole('button', { name: /^Take back from the client/ })
	},
	{
		family: 'files',
		key: 'pass on',
		file: 'lib/work/PassOnDialog.svelte (R19)',
		who: 'Meera (Artist (limited))',
		where: '/my-work, a fix\'s "…" > Pass on',
		shell: 'sidebar',
		mainName: 'Pass on (pass-on-submit)',
		open: async (c) => {
			const f = myWork(c.world);
			await signInAs(c.page, f.artist_email);
			await go(c.page, '/my-work');
			return fromMenu(c.page, c.page.locator(`[data-work-fix="${f.fix.comment}"]`), /^More for/, /^Pass on/);
		},
		dialog: dialogNamed('Pass on'),
		main: (d) => d.getByTestId('pass-on-submit')
	},

	// ---- the shared ones ----
	{
		family: 'shared',
		key: 'confirm',
		file: 'lib/ui/ConfirmHost.svelte',
		who: "Sales manager, on rep A's lead (the rep has a no-answer call waiting for its outcome, which holds him on that person's page)",
		where: '/sales/people/{lead}, the number\'s menu > Remove the number…',
		shell: 'sidebar',
		mainName: "the confirm's own label (danger)",
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			await go(c.page, `/sales/people/${c.world.detail.sales_person}`);
			return numberMenu(c.page, 'Remove the number…');
		},
		dialog: (page) => page.locator('[role="dialog"].confirm'),
		main: (d) => d.locator('.ui-dialog__actions .btn:not(.quiet)')
	},
	{
		family: 'shared',
		key: 'inline edit sheet',
		file: 'lib/ui/InlineEdit.svelte',
		who: 'Sales manager, on a sales company',
		where: '/companies/{sales company}, Company phone',
		shell: 'sidebar',
		mainName: 'Save',
		skip: { laptop: 'from 768 px a field is edited in place, not in a dialog' },
		open: async (c) => {
			await signInAs(c.page, c.world.people.sales_lead.email);
			// The lead page's Edit dialog has plain fields now (UI audit, 23 Dec): the company page's
			// details still open their sheet on a phone.
			await go(c.page, `/companies/${c.world.detail.sales_company}`);
			return press(c.page.getByTestId('company-phone').getByRole('button').first());
		},
		dialog: dialogNamed('Company phone'),
		main: (d) => d.getByRole('button', { name: 'Save' })
	}
];

// ---------------------------------------------------------------------------------------------
// The checks
// ---------------------------------------------------------------------------------------------

/** Controls of the page (not of any dialog) that a tap at their centre would still reach. */
async function reachableBehind(page: Page): Promise<string[]> {
	return page.evaluate(() => {
		const out: string[] = [];
		const layers = '[role="dialog"], [role="alertdialog"], .ui-overlay, [data-bits-dialog-overlay], [role="menu"], [role="listbox"]';
		for (const el of Array.from(document.querySelectorAll('a[href], button, input, [role="button"], [role="link"], [role="tab"]'))) {
			if (el.closest(layers)) continue;
			const r = el.getBoundingClientRect();
			if (r.width < 2 || r.height < 2) continue;
			const x = r.left + r.width / 2;
			const y = r.top + r.height / 2;
			if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
			const hit = document.elementFromPoint(x, y);
			if (hit && (hit === el || el.contains(hit))) {
				out.push(`${el.tagName.toLowerCase()} "${((el as HTMLElement).innerText || el.getAttribute('aria-label') || '').trim().replace(/\s+/g, ' ').slice(0, 40)}"`);
			}
		}
		return out;
	});
}

for (const row of DIALOGS.filter((r) => KEEP.has(r.key))) {
	for (const size of WIDTHS) {
		test(`${row.family}: ${row.key} at ${size.width}`, async ({ page, context, request }) => {
			const why = row.skip?.[size.name];
			test.skip(!!why, why);
			await localOnly(context);
			await page.setViewportSize({ width: size.width, height: size.height });
			const world = await uxWorld(request);
			const opener = await row.open({ page, request, world, phone: size.name === 'phone' });
			const dialog = row.dialog(page);
			mkdirSync(SHOTS, { recursive: true });
			const base = `${row.family}-${shotName(row.key, size.width)}`.replace(/\s+/g, '-');
			await expect(dialog, `${row.key}: the dialog opens`).toBeVisible().catch(async (e) => {
				await page.screenshot({ path: nodePath.join(SHOTS, `${base}-ERR.png`) }).catch(() => {});
				appendFileSync(nodePath.join(SHOTS, 'notes.txt'), `${base}: DID NOT OPEN ${String(e).slice(0, 200)}\n`);
				throw e;
			});
			// Let it settle (Bits moves focus and animates in).
			await page.waitForTimeout(400);
			await page.screenshot({ path: nodePath.join(SHOTS, `${base}.png`) });
			const more = await dialog.evaluate((el) => el.closest('.ui-dialog')?.hasAttribute('data-more-below') ?? null).catch(() => null);
			appendFileSync(nodePath.join(SHOTS, 'notes.txt'), `${base}: data-more-below=${more}\n`);
			if (more) {
				await dialog.evaluate((el) => {
					const d = el.closest('.ui-dialog') as HTMLElement | null;
					if (d) d.scrollTop = d.scrollHeight;
				});
				await page.waitForTimeout(250);
				await page.screenshot({ path: nodePath.join(SHOTS, `${base}-end.png`) });
			}
			if (PRESS.has(row.key)) {
				await row.main(dialog).first().click().catch(() => {});
				await page.waitForTimeout(400);
				await page.screenshot({ path: nodePath.join(SHOTS, `${base}-pressed.png`) });
				const alerts = await dialog.getByRole('alert').allInnerTexts().catch(() => []);
				appendFileSync(nodePath.join(SHOTS, 'notes.txt'), `${base}: pressed empty -> ${JSON.stringify(alerts)} open=${await dialog.isVisible()}\n`);
			}

			const findings: string[] = [];
			const box = await dialog.boundingBox();
			if (!box) findings.push('no box');
			else if (box.x < -1 || box.y < -1 || box.x + box.width > size.width + 1 || box.y + box.height > size.height + 1) {
				findings.push(`not inside the window: x ${Math.round(box.x)}, y ${Math.round(box.y)}, ${Math.round(box.width)}x${Math.round(box.height)} in ${size.width}x${size.height}`);
			}

			const main = row.main(dialog);
			if ((await main.count()) === 0) findings.push(`no main button (${row.mainName})`);
			else {
				await main.first().scrollIntoViewIfNeeded().catch(() => {});
				if (!(await reachable(main.first()))) findings.push(`its main button (${row.mainName}) is not reachable`);
			}

			// A side panel beside the page folds the sidebar while it is open under 1,440 px (spec
			// Part 1; R8: SidePanel sets html[data-side-panel]; the folded sidebar's button is "Open the sidebar").
			const beside = !!row.panel && size.width >= 1024;
			if (beside) {
				const flagged = await page.evaluate(() => document.documentElement.hasAttribute('data-side-panel'));
				if (!flagged) findings.push('html[data-side-panel] is not set while the panel is open');
				if (!(await page.getByRole('button', { name: 'Open the sidebar' }).isVisible())) findings.push('the sidebar is not folded while the panel is open');
			}

			const modal = !beside && !(row.over && size.width >= 1024);
			if (modal) {
				const behind = await reachableBehind(page);
				if (behind.length) findings.push(`the page behind is reachable (${behind.length}): ${behind.slice(0, 6).join('; ')}`);
			}

			if (size.name === 'phone' && row.shell === 'sidebar') {
				const bar = page.locator('[data-bottom-bar]');
				if ((await bar.count()) === 0) findings.push('no bottom bar ([data-bottom-bar]) on this page');
				else if (await reachable(bar.first())) findings.push('the bottom bar is reachable behind it');
			}

			await page.keyboard.press('Escape');
			const closed = await expect(dialog)
				.toBeHidden({ timeout: 3000 })
				.then(() => true)
				.catch(() => false);
			if (!closed) findings.push('Escape did not close it');
			else if (beside) {
				const cleared = await expect(page.locator('html[data-side-panel]'))
					.toHaveCount(0, { timeout: 2000 })
					.then(() => true)
					.catch(() => false);
				if (!cleared) findings.push('html[data-side-panel] is still set after the panel closed');
				const open = await expect(page.getByRole('button', { name: 'Fold the sidebar' }))
					.toBeVisible({ timeout: 2000 })
					.then(() => true)
					.catch(() => false);
				if (!open) findings.push('the sidebar did not open again after the panel closed');
			}
			if (closed && opener) {
				const back = await expect(opener)
					.toBeFocused({ timeout: 2000 })
					.then(() => true)
					.catch(() => false);
				if (!back) {
					const at = await page.evaluate(() => {
						const a = document.activeElement as HTMLElement | null;
						return a ? `${a.tagName.toLowerCase()} "${(a.innerText || a.getAttribute('aria-label') || '').trim().slice(0, 40)}"` : 'nothing';
					});
					findings.push(`focus did not return to the control that opened it (it is on ${at})`);
				}
			}

			appendFileSync(nodePath.join(SHOTS, 'notes.txt'), `${base} (${row.file}): ${findings.length ? findings.join(' | ') : 'ok'}\n`);
		});
	}
}

test('zz keep the artifact', async () => {
	expect(API, 'fails on purpose so CI keeps the screenshots').toBe('keep');
});
