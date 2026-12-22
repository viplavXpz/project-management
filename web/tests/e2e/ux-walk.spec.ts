/**
 * The inventory walk (UI redesign spec, "Verification before the owner is asked to release",
 * item 1; plan Task V1): every row of the spec's page table, for every person who can reach it,
 * at 390, 768, 1280, 1366 and 1600 px. Written before the redesign is built: it is the
 * definition of done of Parts S, F and P, and most rows fail until they land (old Settings
 * addresses 404, there is no sidebar or bottom bar yet).
 *
 * Slow: it runs only with `UX_WALK=1`. Screenshots go to `UX_OUT` (default
 * `../../ux-review/ui-redesign`, relative to web/), named `{person}-{width}-{page}-full.png` and
 * `-window.png`. One test per (person, width), titled `{person} at {width}`, so `-g "admin at
 * 1366"` runs one row; `UX_PAGES=home,projects` walks only those pages of it.
 *
 * Per page it collects every finding, then the test fails once with a readable list:
 * - sideways scroll;
 * - an axe violation (WCAG 2.2 AA: wcag2a, wcag2aa, wcag21a, wcag21aa, wcag22aa);
 * - a console error or an uncaught page error;
 * - a failed request (4xx/5xx or a network failure), less the EXPECTED ones below, each with its reason;
 * - a tap target under 24 px, outside running text (an inline link in a sentence is exempt);
 * - text under 12 px;
 * - an `<a href>` to an old Settings address (`/admin…`, `/sales/settings…`);
 * - landing on another address than the one asked for (a redirect);
 * - a visible, enabled button that is not `reachable` once scrolled to the middle of the window
 *   (something covers it: the bottom bar, a sticky bar, the call card, a toast).
 *
 * The tables (PERSONS, PAGES, WIDTHS) are the inventory: later tasks read them to know which rows
 * exist. A page is walked for a person when the person is in its `who`; a detail page is opened
 * by the fixture's id, or, for the people in `found`, by the first link of its kind on the pages
 * walked before it.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type ConsoleMessage, type Page, type Request, type Response } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { withoutTopBarOverlap } from './axe-top-bar';
import { localOnly, signInAs } from './sales-helpers';
import { WEB } from './stack';
import { uxWorld, type UxPersonKey, type UxWorld } from './ux-world';

test.skip(!process.env.UX_WALK, 'the inventory walk is slow: run it with UX_WALK=1');
test.use({ baseURL: WEB });
// One (person, width) walks up to ~55 pages.
test.describe.configure({ timeout: 45 * 60_000 });

/**
 * `../../ux-review/ui-redesign` from web/ of the main checkout, i.e. the review folder beside the
 * repository. In a worktree (`<repo>/.claude/worktrees/<name>/web`) it is the same folder: the
 * one beside the main checkout, not one inside `.claude`.
 */
function defaultOut(): string {
	const repo = path.resolve(process.cwd(), '..');
	const main = repo.split(`${path.sep}.claude${path.sep}worktrees${path.sep}`)[0];
	return path.resolve(main, '..', 'ux-review', 'ui-redesign');
}
const OUT = path.resolve(process.env.UX_OUT ?? defaultOut());

// ---------------------------------------------------------------------------------------------
// The persons (spec Verification 1): who signs in, and whose preview the Admin starts.
// ---------------------------------------------------------------------------------------------

export const PERSONS = [
	'admin',
	'admin_takes_leads',
	'lead_artist',
	'artist',
	'freelancer',
	'client',
	'sales_lead',
	'rep',
	'preview_rep',
	'preview_artist',
	'signed_out'
] as const;
export type Walker = (typeof PERSONS)[number];

/** How each walker gets in: signs in as a world person, or is the Admin previewing one. */
const SIGN_IN: Record<Walker, { as: UxPersonKey | null; preview?: UxPersonKey }> = {
	admin: { as: 'admin' },
	admin_takes_leads: { as: 'admin_takes_leads' },
	lead_artist: { as: 'lead_artist' },
	artist: { as: 'artist' },
	freelancer: { as: 'freelancer' },
	client: { as: 'client' },
	sales_lead: { as: 'sales_lead' },
	rep: { as: 'rep' },
	preview_rep: { as: 'admin', preview: 'rep' },
	preview_artist: { as: 'admin', preview: 'artist' },
	signed_out: { as: null }
};

export const WIDTHS = [
	{ width: 390, height: 844 },
	{ width: 768, height: 1024 },
	{ width: 1280, height: 800 },
	{ width: 1366, height: 768 },
	{ width: 1600, height: 900 }
] as const;

// Groups of walkers, by the rights the spec's tables follow (pre-flight facts, "Roles").
const ADMINS: Walker[] = ['admin', 'admin_takes_leads'];
/** project.create (Projects' New project, Settings > Clients). */
const CREATES: Walker[] = [...ADMINS, 'lead_artist', 'artist', 'preview_artist'];
/** Studio roles that see Projects (the Freelancer too). */
const STUDIO: Walker[] = [...CREATES, 'freelancer'];
/**
 * CREATES less the Admin's preview of the Artist: a preview is read-only, so the API refuses
 * project.create there (it is a mutating right) and the pages that load by it (New project,
 * Settings > Clients) answer Not found by design. The preview shows no link to them.
 */
const CREATES_NOT_PREVIEW: Walker[] = CREATES.filter((p) => p !== 'preview_artist');
/** sales.use */
const SALES: Walker[] = [...ADMINS, 'sales_lead', 'rep', 'preview_rep'];
/** sales.see_all, sales.import, sales.assign, sales.settings, sales.calling_admin */
const SALES_TEAM: Walker[] = [...ADMINS, 'sales_lead'];
const SIGNED_IN: Walker[] = PERSONS.filter((p) => p !== 'signed_out');

// ---------------------------------------------------------------------------------------------
// The pages (spec Part 2, "Every page", and the Settings table of Part 1), by their NEW addresses.
// ---------------------------------------------------------------------------------------------

type Width = 'W' | 'R' | 'full' | 'own';

/** A request that is allowed to fail on one page, and why. */
interface Expected {
	status?: number;
	url: RegExp;
	why: string;
}

export interface PageRow {
	/** The screenshot's page name. */
	key: string;
	/** The spec's row this page belongs to. */
	row: string;
	width: Width;
	/** The address; a detail page reads the fixture's ids. */
	path: (w: UxWorld) => string;
	/** Who walks it (by its address). */
	who: Walker[];
	/** Who walks it through the first link matching `link` on the pages walked before it. */
	found?: Walker[];
	link?: RegExp;
	/** Turns the link found into the address walked (default: the link itself). */
	fromLink?: (link: string) => string;
	expected?: Expected[];
	/** Console errors allowed on this page: matched on the message's location URL, with why. */
	expectedConsole?: Expected[];
}

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const at = (p: string) => () => p;

/** The statics, then one detail page of each kind. */
export const PAGES: PageRow[] = [
	// Studio
	{ key: 'home', row: 'Home (studio) / Client: Home', width: 'W', path: at('/'), who: [...ADMINS, 'lead_artist', 'artist', 'preview_artist', 'client'] },
	// A client has no Projects page (the spec's table has none; /projects sends them Home).
	{ key: 'projects', row: 'Projects', width: 'W', path: at('/projects'), who: STUDIO },
	{ key: 'projects-new', row: 'New project', width: 'W', path: at('/projects/new'), who: CREATES_NOT_PREVIEW },
	{ key: 'schedule', row: 'Schedule', width: 'W', path: at('/schedule'), who: CREATES },
	{ key: 'my-work', row: 'My work', width: 'W', path: at('/my-work'), who: STUDIO },
	{ key: 'notifications', row: 'Notifications', width: 'R', path: at('/notifications'), who: SIGNED_IN },
	{ key: 'help', row: 'Help (3 pages)', width: 'R', path: at('/help'), who: SIGNED_IN },
	// Every studio-side person, sales people included (its gate is `side === 'studio'`).
	{ key: 'help-sharing-and-qc', row: 'Help (3 pages)', width: 'R', path: at('/help/sharing-and-qc'), who: [...STUDIO, 'sales_lead', 'rep', 'preview_rep'] },
	// Only who records decisions or reads the audit (`canReadCorrectionHelp`: client_decision.record
	// or audit.view): the Admins, the Lead Artist and the staff Artist. The Freelancer gets Not found.
	{ key: 'help-correcting-recorded-decisions', row: 'Help (3 pages)', width: 'R', path: at('/help/correcting-recorded-decisions'), who: CREATES },
	// Sales
	{ key: 'sales-today', row: 'Today', width: 'W', path: at('/sales/today'), who: SALES },
	{ key: 'sales-inbox', row: 'Inbox', width: 'W', path: at('/sales/inbox'), who: SALES },
	{ key: 'sales-people', row: 'People', width: 'W', path: at('/sales/people'), who: SALES },
	{ key: 'sales-companies', row: 'Companies, Company', width: 'W', path: at('/sales/companies'), who: SALES },
	{ key: 'sales-numbers', row: 'Numbers / My numbers', width: 'W', path: at('/sales/numbers'), who: SALES },
	{ key: 'sales-team', row: 'Team', width: 'W', path: at('/sales/team'), who: SALES_TEAM },
	{ key: 'sales-imports', row: 'Imports, Import', width: 'W', path: at('/sales/imports'), who: SALES_TEAM },
	{ key: 'sales-parked', row: 'Parked', width: 'W', path: at('/sales/parked'), who: SALES_TEAM },
	// Settings (Part 1's table; the groups show by today's rights)
	{ key: 'settings-notifications', row: 'Settings: Notifications', width: 'R', path: at('/settings/notifications'), who: SIGNED_IN },
	{ key: 'settings-email', row: 'Settings: Email and calendar', width: 'R', path: at('/settings/email'), who: SALES },
	{ key: 'settings-people', row: 'Settings: People', width: 'W', path: at('/settings/people'), who: ADMINS },
	{ key: 'settings-roles', row: 'Settings: Roles, Role', width: 'W', path: at('/settings/roles'), who: ADMINS },
	{ key: 'settings-clients', row: 'Settings: Clients, Calendar, Audit, Health', width: 'W', path: at('/settings/clients'), who: CREATES_NOT_PREVIEW },
	{ key: 'settings-calendar', row: 'Settings: Clients, Calendar, Audit, Health', width: 'W', path: at('/settings/calendar'), who: ADMINS },
	...(['statuses', 'day', 'team', 'calling', 'whatsapp', 'email', 'reminders', 'board', 'reasons'] as const).map(
		(s): PageRow => ({
			key: `settings-sales-${s}`,
			row: { statuses: 'Settings: Sales > Statuses, The day, Team', day: 'Settings: Sales > Statuses, The day, Team', team: 'Settings: Sales > Statuses, The day, Team', calling: 'Settings: Sales > Calling', whatsapp: 'Settings: Sales > WhatsApp', email: 'Settings: Sales > Email templates', reminders: 'Settings: Sales > Meeting reminders', board: 'Settings: Sales > Team board', reasons: 'Settings: Sales > Reasons' }[s],
			width: ['team', 'whatsapp', 'email'].includes(s) ? 'W' : 'R',
			path: at(`/settings/sales/${s}`),
			who: SALES_TEAM
		})
	),
	{ key: 'settings-health', row: 'Settings: Clients, Calendar, Audit, Health', width: 'R', path: at('/settings/health'), who: ADMINS },
	{ key: 'settings-ai-helper', row: 'Settings: AI helper', width: 'R', path: at('/settings/ai-helper'), who: ADMINS },
	{ key: 'settings-audit', row: 'Settings: Clients, Calendar, Audit, Health', width: 'W', path: at('/settings/audit'), who: ADMINS },
	// R24: only holders of sales.settings, users.manage or settings.manage; a rep's foot block opens /settings/email.
	{ key: 'settings-setup', row: 'Settings: Setup', width: 'R', path: at('/settings/setup'), who: SALES_TEAM },
	// Dev pages (they exist with PUBLIC_TEST_HARNESS=1, as in this suite)
	{ key: 'dev-ui-kit', row: 'Dev pages', width: 'W', path: at('/dev/ui-kit'), who: ['admin'] },
	{ key: 'dev-media-harness', row: 'Dev pages', width: 'W', path: at('/dev/media-harness'), who: ['admin'] },
	{ key: 'dev-upload-harness', row: 'Dev pages', width: 'W', path: (w) => `/dev/upload-harness?project=${w.detail.project}`, who: ['admin'] },
	// Not found keeps the shell
	{
		key: 'not-found',
		row: 'Not found, error',
		width: 'R',
		path: at('/no-such-page'),
		who: SIGNED_IN,
		expected: [{ status: 404, url: /\/no-such-page$/, why: 'the page is there to say Not found' }],
		// The browser logs the document's own 404 as "Failed to load resource" at that address.
		expectedConsole: [{ url: /\/no-such-page$/, why: "the browser's own log line for the page's 404" }]
	},
	// Signed out
	{ key: 'sign-in', row: 'Sign-in, code, unsubscribe', width: 'own', path: at('/sign-in'), who: ['signed_out'] },
	{ key: 'unsubscribe', row: 'Sign-in, code, unsubscribe', width: 'own', path: at('/unsubscribe'), who: ['signed_out'] },

	// ---- one detail page of each kind ----
	{
		key: 'project',
		row: 'Project: Overview, Versions, Files, History, People',
		width: 'W',
		path: (w) => `/projects/${w.detail.project}`,
		who: CREATES,
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}$`)
	},
	{
		key: 'project-versions',
		row: 'Project: Overview, Versions, Files, History, People',
		width: 'W',
		path: (w) => `/projects/${w.detail.project}/versions`,
		who: CREATES,
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}/versions$`)
	},
	{
		key: 'project-files',
		row: 'Project: Overview, Versions, Files, History, People',
		width: 'W',
		path: (w) => `/projects/${w.detail.project}/files`,
		who: CREATES,
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}/files$`)
	},
	{
		key: 'project-history',
		row: 'Project: Overview, Versions, Files, History, People',
		width: 'W',
		path: (w) => `/projects/${w.detail.project}/history`,
		who: CREATES,
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}/history$`)
	},
	{
		// The project's Team (was People) is a page of its own since the 13 Dec screen review (the
		// old `?open=people` address lands on it).
		key: 'project-people',
		row: 'Project: Overview, Versions, Files, History, Team',
		width: 'W',
		path: (w) => `/projects/${w.detail.project}/people`,
		who: CREATES,
		// The Freelancer: the Team page of the first project of hers linked from her pages.
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}$`),
		fromLink: (l) => `${l}/people`
	},
	{
		key: 'review-room',
		row: 'Review room',
		width: 'full',
		path: (w) => `/projects/${w.detail.review_room.project_id}/versions/${w.detail.review_room.version_id}`,
		who: ADMINS
	},
	{
		// SCH-A's version with the client's fix (my-work fixture): the Lead Artist leads SCH-A and the
		// staff Artist works on it.
		key: 'review-room',
		row: 'Review room',
		width: 'full',
		path: (w) => `/projects/${w.detail.project}/versions/${(w.fixtures.my_work as { fix: { version: string } }).fix.version}`,
		who: ['lead_artist', 'artist', 'preview_artist'],
		found: ['freelancer'],
		link: new RegExp(`^/projects/${UUID}/versions/${UUID}$`)
	},
	{ key: 'client-project', row: 'Client: Home, Project, Files, History, People', width: 'own', path: (w) => `/projects/${w.detail.client_project}`, who: ['client'] },
	{ key: 'client-project-files', row: 'Client: Home, Project, Files, History, People', width: 'own', path: (w) => `/projects/${w.detail.client_project}/files`, who: ['client'] },
	{ key: 'client-project-history', row: 'Client: Home, Project, Files, History, People', width: 'own', path: (w) => `/projects/${w.detail.client_project}/history`, who: ['client'] },
	{ key: 'client-project-people', row: 'Client: Home, Project, Files, History, People', width: 'own', path: (w) => `/projects/${w.detail.client_project}/people`, who: ['client'] },
	{
		key: 'client-review-room',
		row: 'Review room',
		width: 'full',
		path: (w) => `/projects/${w.detail.client_review_room.project_id}/versions/${w.detail.client_review_room.version_id}`,
		who: ['client']
	},
	{ key: 'sales-person', row: 'Lead', width: 'W', path: (w) => `/sales/people/${w.detail.sales_person}`, who: SALES },
	{
		// Tidal Watches is the Admin who takes leads' company; a rep opens one of their own.
		key: 'sales-company',
		row: 'Companies, Company',
		width: 'W',
		path: (w) => `/companies/${w.detail.sales_company}`,
		who: SALES_TEAM,
		found: ['rep', 'preview_rep'],
		link: new RegExp(`^/companies/${UUID}$`)
	},
	{ key: 'sales-import', row: 'Imports, Import', width: 'W', path: (w) => `/sales/imports/${w.detail.sales_import}`, who: SALES_TEAM },
	{ key: 'settings-role', row: 'Settings: Roles, Role', width: 'W', path: (w) => `/settings/roles/${w.detail.role}`, who: ADMINS },
	{ key: 'settings-person-data', row: 'Settings: People', width: 'R', path: (w) => `/settings/people/${w.detail.studio_person}/data`, who: ADMINS }
];

/**
 * Not walked, and why (so no row of the spec is dropped silently):
 * - "Sign-in, code": `/sign-in/code` without a sign-in under way sends the person back to
 *   `/sign-in` (303), which is walked.
 * - "Not found, error": an error page cannot be caused on purpose; Not found is walked.
 * - The client's date answer (`detail.client_date_answer`) is a card on the client's Home and
 *   Project, which are walked.
 */

/** Requests that may fail on any page, and why. */
const EXPECTED_EVERYWHERE: Expected[] = [
	// Leaving a page cancels what it still had in flight (its live connection, a slow image).
	{ url: /net::ERR_ABORTED/, why: 'cancelled because the walk moved on to the next page' }
];

// ---------------------------------------------------------------------------------------------
// The checks
// ---------------------------------------------------------------------------------------------

interface Measures {
	sideways: { scroll: number; client: number } | null;
	smallTargets: string[];
	smallText: string[];
	oldLinks: string[];
}

/** Measured in the page: sideways scroll, small targets and text, links to old addresses. */
function measure(): Measures {
	const root = document.documentElement;
	const hidden = (e: Element) => {
		const s = getComputedStyle(e);
		if (s.display === 'none' || s.visibility === 'hidden') return true;
		const r = e.getBoundingClientRect();
		if (r.width === 0 || r.height === 0) return true;
		// Visually hidden for screen readers only (the sr-only pattern: 1 px, clipped).
		return r.width <= 1 && r.height <= 1;
	};
	const srOnly = (e: Element | null): boolean => {
		for (let n = e; n; n = n.parentElement) {
			const s = getComputedStyle(n);
			const r = n.getBoundingClientRect();
			if ((s.clip && s.clip !== 'auto') || s.clipPath === 'inset(50%)' || (r.width <= 1 && r.height <= 1 && s.overflow === 'hidden')) return true;
		}
		return false;
	};
	// Where it sits (its own classes, and its parent's), so a finding can be found in the source.
	const where = (e: Element) => {
		const c = (n: Element | null) => (n ? Array.from(n.classList).filter((k) => !k.startsWith('svelte-')).join('.') : '');
		const own = c(e);
		const up = c(e.parentElement);
		return ` <${e.parentElement?.tagName.toLowerCase() ?? ''}${up ? '.' + up : ''}>${own ? ' .' + own : ''}`;
	};
	const describe = (e: Element) =>
		`${e.tagName.toLowerCase()} "${((e as HTMLElement).innerText || e.getAttribute('aria-label') || e.getAttribute('title') || '').trim().replace(/\s+/g, ' ').slice(0, 40)}"${where(e)}`;

	// An inline link in a line of text is running text (WCAG 2.5.8's inline exception): the parent
	// holds other text than the link's own, whether beside it or in a sibling span ("Alpha, 3 days late").
	const inRunningText = (e: Element) => {
		if (e.tagName !== 'A' || getComputedStyle(e).display !== 'inline') return false;
		const parent = e.parentElement;
		if (!parent) return false;
		const own = (e.textContent ?? '').replace(/\s+/g, ' ').trim();
		const all = (parent.textContent ?? '').replace(/\s+/g, ' ').trim();
		return all.length > own.length && all.replace(own, '').replace(/[\s,.;:·()-]/g, '').length > 0;
	};
	// A link or button whose ::before or ::after stretches around it (ListRow: "the whole row is the
	// target"; a small marker given a larger tap area) is hit anywhere on that box: that box is the
	// target, not the words.
	const stretched = (e: Element) => {
		let best: { w: number; h: number } | null = null;
		for (const pseudo of ['::before', '::after']) {
			const c = getComputedStyle(e, pseudo);
			if (c.content === 'none' || c.content === 'normal' || c.position !== 'absolute') continue;
			const w = parseFloat(c.width);
			const h = parseFloat(c.height);
			if (Number.isFinite(w) && Number.isFinite(h) && (!best || w * h > best.w * best.h)) best = { w, h };
		}
		return best;
	};

	const smallTargets: string[] = [];
	const targets = document.querySelectorAll(
		'a[href], button, input:not([type="hidden"]), select, textarea, summary, [role="button"], [role="link"], [role="tab"], [role="switch"], [role="checkbox"], [role="radio"], [role="menuitem"], [role="option"], [role="combobox"]'
	);
	for (const e of Array.from(targets)) {
		if (hidden(e) || srOnly(e) || inRunningText(e)) continue;
		// A native control drawn by its label (the label is the target).
		if (e.tagName === 'INPUT' && parseFloat(getComputedStyle(e).opacity) === 0) continue;
		const r = e.getBoundingClientRect();
		const st = stretched(e);
		const w = st ? Math.max(r.width, st.w) : r.width;
		const h = st ? Math.max(r.height, st.h) : r.height;
		if (w < 24 || h < 24) smallTargets.push(`${describe(e)} ${Math.round(r.width)}x${Math.round(r.height)}`);
	}

	const smallText: string[] = [];
	const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
	while (walker.nextNode()) {
		const n = walker.currentNode;
		const p = n.parentElement;
		const text = (n.textContent ?? '').trim();
		if (!p || !text || hidden(p) || srOnly(p)) continue;
		// The review room's watermark (aria-hidden, 11% opacity, small on purpose, drawn over the
		// picture to name who is looking) is not content to read.
		if (p.closest('[data-testid="watermark"]')) continue;
		const size = parseFloat(getComputedStyle(p).fontSize);
		// A size of 0 draws nothing: the round Call button keeps its words as its name only (ListRow).
		if (size === 0) continue;
		if (size < 12) smallText.push(`${size}px "${text.replace(/\s+/g, ' ').slice(0, 40)}"`);
	}

	const oldLinks = Array.from(document.querySelectorAll('a[href]'))
		.map((a) => new URL((a as HTMLAnchorElement).href, location.href))
		.filter((u) => u.origin === location.origin)
		.map((u) => u.pathname + u.search)
		.filter((p) => /^\/(admin|sales\/settings)(\/|$|\?)/.test(p));

	return {
		sideways: root.scrollWidth > root.clientWidth + 1 ? { scroll: root.scrollWidth, client: root.clientWidth } : null,
		smallTargets,
		smallText,
		oldLinks: Array.from(new Set(oldLinks))
	};
}

/** Same-origin page links on this page (for detail pages found by their links). */
const linksOn = (page: Page) =>
	page.evaluate(() =>
		Array.from(document.querySelectorAll('a[href]'))
			.map((a) => new URL((a as HTMLAnchorElement).href, location.href))
			.filter((u) => u.origin === location.origin)
			.map((u) => u.pathname)
	);

/**
 * Every visible, enabled button that a tap cannot reach once it is scrolled to the window's middle.
 * One pass inside the page (a page like the Schedule has hundreds of buttons; one round trip per
 * button, each re-resolving the selector, took longer than the walk's timeout). Same test as
 * `reachable` (reach.ts): a hit at the start, centre and end of the button's middle line lands on it.
 */
async function unreachableButtons(page: Page): Promise<string[]> {
	return page.evaluate(() => {
		const out: string[] = [];
		const buttons = Array.from(document.querySelectorAll('button:not([disabled]), [role="button"]:not([aria-disabled="true"])'));
		// Behind an open modal (a phone's side-panel sheet, a dialog) the page is covered on purpose
		// (ux-dialogs.spec.ts checks that it cannot be reached); only the modal's own buttons count.
		const modal = document.querySelector('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], dialog[open]');
		for (const el of buttons) {
			if (modal && !modal.contains(el)) continue;
			const s = getComputedStyle(el);
			if (s.visibility === 'hidden' || s.display === 'none') continue;
			let r = el.getBoundingClientRect();
			if (r.width <= 1 || r.height <= 1) continue;
			// Each of the start, centre and end of the middle line is tapped with that part scrolled
			// into view (a bar wider than the window cannot show all three at once).
			const at = (inline: 'start' | 'center' | 'end', point: 'start' | 'centre' | 'end') => {
				el.scrollIntoView({ block: 'center', inline, behavior: 'instant' });
				r = el.getBoundingClientRect();
				const x = point === 'start' ? r.left + Math.min(12, r.width / 2) : point === 'centre' ? r.left + r.width / 2 : r.right - Math.min(12, r.width / 2);
				const hit = document.elementFromPoint(x, r.top + r.height / 2);
				return !!hit && (hit === el || el.contains(hit));
			};
			const ok = at('start', 'start') && at('center', 'centre') && at('end', 'end');
			if (ok) continue;
			const name = (el.getAttribute('aria-label') ?? (el as HTMLElement).innerText ?? '').trim().replace(/\s+/g, ' ').slice(0, 50);
			const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
			let covered = 'outside the window';
			if (hit) {
				const by = hit.closest('[data-bottom-bar], [data-testid], [aria-label], nav, header, aside, dialog, [role="dialog"]') ?? hit;
				covered = `${by.tagName.toLowerCase()}${by.getAttribute('data-testid') ? `[data-testid=${by.getAttribute('data-testid')}]` : ''}${by.hasAttribute('data-bottom-bar') ? '[data-bottom-bar]' : ''}`;
			}
			out.push(`"${name}" covered by ${covered}`);
		}
		return out;
	});
}

const isExpected = (text: string, status: number | null, list: Expected[]) =>
	list.some((e) => e.url.test(text) && (e.status === undefined || e.status === status));

async function visit(page: Page, who: Walker, width: number, row: PageRow, address: string): Promise<{ findings: string[]; links: string[] }> {
	const findings: string[] = [];
	const expected = [...EXPECTED_EVERYWHERE, ...(row.expected ?? [])];
	const consoleErrors: string[] = [];
	const failed: string[] = [];
	const onConsole = (m: ConsoleMessage) => {
		if (m.type() !== 'error') return;
		const at = m.location()?.url ?? '';
		if ((row.expectedConsole ?? []).some((e) => e.url.test(at))) return;
		consoleErrors.push(m.text().slice(0, 200));
	};
	const onPageError = (e: Error) => consoleErrors.push(`uncaught: ${e.message.slice(0, 200)}`);
	const onResponse = (r: Response) => {
		const url = r.url();
		const short = `${r.status()} ${r.request().method()} ${new URL(url).pathname}`;
		if (r.status() >= 400 && !isExpected(url, r.status(), expected)) failed.push(short);
	};
	const onFailed = (r: Request) => {
		const why = r.failure()?.errorText ?? 'failed';
		const short = `${why} ${r.method()} ${r.url()}`;
		if (!isExpected(short, null, expected)) failed.push(short);
	};
	page.on('console', onConsole);
	page.on('pageerror', onPageError);
	page.on('response', onResponse);
	page.on('requestfailed', onFailed);
	try {
		await page.goto(address, { waitUntil: 'domcontentloaded' });
		await page.locator('html[data-hydrated]').waitFor({ timeout: 20_000 }).catch(() => findings.push('never hydrated (no html[data-hydrated] in 20 s)'));
		await page.waitForLoadState('networkidle', { timeout: 8_000 }).catch(() => {});
		await page.waitForTimeout(300);
	} catch (e) {
		findings.push(`could not open: ${String(e).slice(0, 200)}`);
	}
	// The page itself, not another one it sends the person to (today /projects sends a studio
	// Admin to Home; the redesign gives Projects its own page).
	const asked = new URL(address, WEB);
	const landed = new URL(page.url());
	if (landed.pathname !== asked.pathname) findings.push(`landed on ${landed.pathname}${landed.search} instead of ${asked.pathname}`);

	const base = `${who}-${width}-${row.key}`;
	await page.evaluate(() => window.scrollTo(0, 0)).catch(() => {});
	await page.screenshot({ path: path.join(OUT, `${base}-window.png`) }).catch((e) => findings.push(`window screenshot failed: ${String(e).slice(0, 120)}`));
	await page.screenshot({ path: path.join(OUT, `${base}-full.png`), fullPage: true }).catch((e) => findings.push(`full screenshot failed: ${String(e).slice(0, 120)}`));

	const m = await page.evaluate(measure).catch((e) => {
		findings.push(`could not measure: ${String(e).slice(0, 120)}`);
		return null;
	});
	if (m?.sideways) findings.push(`sideways scroll: ${m.sideways.scroll}px wide in ${m.sideways.client}px`);
	if (m?.smallTargets.length) findings.push(`tap targets under 24 px (${m.smallTargets.length}): ${Array.from(new Set(m.smallTargets)).slice(0, 12).join('; ')}`);
	if (m?.smallText.length) findings.push(`text under 12 px (${m.smallText.length}): ${m.smallText.slice(0, 5).join('; ')}`);
	if (m?.oldLinks.length) findings.push(`links to old Settings addresses: ${m.oldLinks.join(', ')}`);

	try {
		// The watermark is decorative (aria-hidden, 11% opacity by design): not a reading surface.
		const result = await new AxeBuilder({ page }).exclude('[data-testid="watermark"]').withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
		for (const v of await withoutTopBarOverlap(page, result.violations)) {
			findings.push(`axe ${v.id} (${v.impact}) x${v.nodes.length}: ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' | ')}`);
		}
	} catch (e) {
		findings.push(`axe could not run: ${String(e).slice(0, 120)}`);
	}

	const covered = await unreachableButtons(page).catch((e) => [`could not check the buttons: ${String(e).slice(0, 120)}`]);
	if (covered.length) findings.push(`buttons not reachable (${covered.length}): ${covered.slice(0, 8).join('; ')}`);

	const links = await linksOn(page).catch(() => [] as string[]);
	page.off('console', onConsole);
	page.off('pageerror', onPageError);
	page.off('response', onResponse);
	page.off('requestfailed', onFailed);
	if (consoleErrors.length) findings.push(`console errors (${consoleErrors.length}): ${consoleErrors.slice(0, 5).join(' | ')}`);
	if (failed.length) findings.push(`failed requests (${failed.length}): ${Array.from(new Set(failed)).slice(0, 8).join(', ')}`);
	return { findings, links };
}

/** The pages this walker walks, in table order (statics first). `UX_PAGES` narrows them. */
export function pagesFor(who: Walker): PageRow[] {
	const only = process.env.UX_PAGES?.split(',').map((s) => s.trim()).filter(Boolean);
	return PAGES.filter((p) => p.who.includes(who) || p.found?.includes(who)).filter((p) => !only || only.includes(p.key));
}

for (const who of PERSONS) {
	for (const size of WIDTHS) {
		test(`${who} at ${size.width}`, async ({ page, context, request }) => {
			mkdirSync(OUT, { recursive: true });
			await localOnly(context);
			await page.setViewportSize(size);
			const world = await uxWorld(request);
			const how = SIGN_IN[who];
			if (how.as) await signInAs(page, world.people[how.as].email);
			if (how.preview) {
				const started = await page.request.post(`/api/admin/preview/${world.people[how.preview].id}`);
				expect(started.status(), `the preview of ${how.preview} starts`).toBe(204);
			}

			const report: string[] = [];
			const seen: string[] = [];
			for (const row of pagesFor(who)) {
				let address: string | undefined;
				if (row.who.includes(who)) {
					address = row.path(world);
				} else if (row.link) {
					const link = seen.find((l) => row.link!.test(l));
					if (!link) {
						// Not applicable, not a finding: the person's pages in the fixture hold no page of this
						// kind (the Freelancer's projects have no review version). Recorded on the test.
						test.info().annotations.push({ type: 'not applicable', description: `${row.key}: no link to a page of this kind on the pages walked before it` });
						continue;
					}
					address = row.fromLink ? row.fromLink(link) : link;
				}
				if (!address) continue;
				const { findings, links } = await visit(page, who, size.width, row, address);
				seen.push(...links);
				if (findings.length) report.push(`${row.key} (${address}):\n    - ${findings.join('\n    - ')}`);
			}
			expect(report, `${who} at ${size.width}px, ${report.length} page(s) with findings:\n  ${report.join('\n  ')}`).toEqual([]);
		});
	}
}
