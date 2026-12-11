import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GUIDES } from './catalogue';
import { MISSING_AFTER_MS, createGuides, guides, pathFor, routeMatches } from './run.svelte';
import type { GuideDef } from './types';

// The unit tests run in Node: `document` and `location` are small stand-ins.
const TEST_GUIDES: GuideDef[] = [
	{
		id: 'add-files',
		title: 'Add files for client review',
		when: 'Someone wants to upload a file for the client.',
		steps: [
			{ page: '/projects/[id]', target: 'milestone', text: 'Open the milestone.' },
			{ page: '/projects/[id]', target: 'add-files', text: 'Press Add files.', waitFor: 'click' },
			{ page: '/projects/[id]', target: 'send', text: 'Send it.' }
		]
	}
];

interface FakeEl {
	focus: ReturnType<typeof vi.fn>;
	isConnected: boolean;
	addEventListener: (type: string, fn: () => void) => void;
	removeEventListener: (type: string, fn: () => void) => void;
	click(): void;
	getClientRects(): unknown[];
}
/** A stand-in element; `shown: false` is one in the page but not drawn (display: none). */
function el(shown = true): FakeEl {
	let listeners: (() => void)[] = [];
	return {
		focus: vi.fn(),
		isConnected: true,
		getClientRects: () => (shown ? [{}] : []),
		addEventListener: (_t, fn) => void listeners.push(fn),
		removeEventListener: (_t, fn) => void (listeners = listeners.filter((l) => l !== fn)),
		click: () => listeners.forEach((l) => l())
	};
}

let onScreen: Record<string, FakeEl>;
let opener: FakeEl;

beforeEach(() => {
	vi.useFakeTimers();
	onScreen = {};
	opener = el();
	vi.stubGlobal('document', {
		activeElement: opener,
		querySelector: (sel: string) => {
			const m = sel.match(/^\[data-guide="(.+)"\]$/);
			return (m && onScreen[m[1]]) ?? null;
		}
	});
	vi.stubGlobal('location', { pathname: '/projects/7' });
});

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

describe('guides', () => {
	it('start with an unknown id returns false and starts nothing', () => {
		expect(guides.start('no-such-guide')).toBe(false);
		expect(guides.active).toBeNull();
	});

	it('list() is the catalogue', () => {
		expect(guides.list()).toEqual(GUIDES);
	});

	it('start_sets_active_and_next_walks_steps', () => {
		const g = createGuides(TEST_GUIDES);
		onScreen = { milestone: el(), 'add-files': el(), send: el() };
		expect(g.start('add-files')).toBe(true);
		expect(g.active).toBe('add-files');
		expect(g.step).toBe(0);
		expect(g.count).toBe(3);
		expect(g.current?.target).toBe('milestone');

		g.next();
		expect(g.step).toBe(1);
		expect(g.current?.target).toBe('add-files');
		g.back();
		expect(g.step).toBe(0);
		g.back(); // nothing before the first step
		expect(g.step).toBe(0);

		g.next();
		g.next();
		expect(g.step).toBe(2);
		expect(g.last).toBe(true);
		g.next(); // Done on the last step
		expect(g.active).toBeNull();
		expect(g.current).toBeNull();
		g.stop();
	});

	it('a step on a menu item that is not drawn opens the menu once (More on a phone), then points at it', () => {
		const g = createGuides([{ id: 'menu', title: 'Menu', when: 'x', steps: [{ page: '/projects/[id]', target: 'nav-parked', text: 'Press Parked.' }] }]);
		const opened = vi.fn(() => {
			onScreen['nav-parked'] = el();
			return true;
		});
		g.openMenu = opened;
		g.start('menu');
		expect(opened).toHaveBeenCalledTimes(1);
		vi.advanceTimersByTime(300);
		expect(g.target).toBe(onScreen['nav-parked']);
		vi.advanceTimersByTime(3000);
		expect(opened).toHaveBeenCalledTimes(1);
		expect(g.missing).toBe(false);
		g.stop();
	});

	it('a menu item already drawn (the sidebar, the bar) opens nothing; other targets never open the menu', () => {
		const opened = vi.fn(() => true);
		const g = createGuides([
			{ id: 'menu', title: 'Menu', when: 'x', steps: [{ page: '/projects/[id]', target: 'nav-today', text: 'Press Today.' }] },
			{ id: 'page', title: 'Page', when: 'x', steps: [{ page: '/projects/[id]', target: 'share', text: 'Share it.' }] }
		]);
		g.openMenu = opened;
		onScreen = { 'nav-today': el() };
		g.start('menu');
		expect(g.target).toBe(onScreen['nav-today']);
		g.stop();
		g.start('page');
		vi.advanceTimersByTime(3000);
		expect(g.missing).toBe(true);
		expect(opened).not.toHaveBeenCalled();
		g.stop();
	});

	it('moves_on_by_itself_when_the_target_is_clicked', () => {
		const g = createGuides(TEST_GUIDES);
		onScreen = { milestone: el(), 'add-files': el(), send: el() };
		g.start('add-files');
		g.next();
		vi.advanceTimersByTime(300);
		expect(g.target).toBe(onScreen['add-files']);
		onScreen['add-files'].click();
		expect(g.step).toBe(2);
		g.stop();
	});

	it('moves_on_by_itself_after_a_navigation', () => {
		const g = createGuides([
			{
				id: 'nav',
				title: 'Nav',
				when: 'x',
				steps: [
					{ page: '/projects/[id]', target: 'tab', text: 'Open Versions.', waitFor: 'navigation' },
					{ page: '/projects/[id]/versions', target: 'share', text: 'Share it.' }
				]
			}
		]);
		// Started elsewhere: the overlay takes the person to the step's page; that is not the step's
		// own page change.
		vi.stubGlobal('location', { pathname: '/work' });
		g.start('nav');
		vi.advanceTimersByTime(300);
		(location as { pathname: string }).pathname = '/projects/7';
		vi.advanceTimersByTime(300);
		expect(g.step).toBe(0);
		onScreen = { tab: el() };
		vi.advanceTimersByTime(300);
		expect(g.step).toBe(0);
		(location as { pathname: string }).pathname = '/projects/7/versions';
		vi.advanceTimersByTime(300);
		expect(g.step).toBe(1);
		g.stop();
	});

	it('a_missing_target_says_so_after_2s', () => {
		const g = createGuides(TEST_GUIDES);
		g.start('add-files');
		expect(g.missing).toBe(false);
		vi.advanceTimersByTime(MISSING_AFTER_MS - 100);
		expect(g.missing).toBe(false);
		vi.advanceTimersByTime(200);
		expect(MISSING_AFTER_MS).toBe(2000);
		expect(g.missing).toBe(true);
		expect(g.target).toBeNull();

		// It turns up later (a slow page): the note points at it again.
		onScreen.milestone = el();
		vi.advanceTimersByTime(300);
		expect(g.missing).toBe(false);
		expect(g.target).toBe(onScreen.milestone);
		g.stop();
	});

	it('a_target_that_is_not_shown_counts_as_missing', () => {
		const g = createGuides(TEST_GUIDES);
		// In the page but hidden (a phone-only layout, a closed menu, hidden by role).
		onScreen = { milestone: el(false) };
		g.start('add-files');
		expect(g.target).toBeNull();
		vi.advanceTimersByTime(MISSING_AFTER_MS + 100);
		expect(g.missing).toBe(true);
		expect(g.target).toBeNull();
		// It is shown later: the note points at it.
		onScreen = { milestone: el() };
		vi.advanceTimersByTime(300);
		expect(g.missing).toBe(false);
		expect(g.target).toBe(onScreen.milestone);
		g.stop();
	});

	it('a_page_change_restarts_the_2s', () => {
		const g = createGuides(TEST_GUIDES);
		g.start('add-files');
		vi.advanceTimersByTime(1500);
		// A slow page load: the address changes, the target comes later.
		(location as { pathname: string }).pathname = '/projects/7/versions';
		vi.advanceTimersByTime(1500);
		expect(g.missing).toBe(false);
		// Seen at the next look (within 250 ms of the change), then 2 s.
		vi.advanceTimersByTime(1000);
		expect(g.missing).toBe(true);
		g.stop();
	});

	it('a_press_before_the_next_look_still_moves_on', () => {
		// The page's own click goes through the document first (capture), as in a browser.
		let docClick: ((e: { target: unknown }) => void) | null = null;
		(document as unknown as Record<string, unknown>).addEventListener = (_t: string, fn: typeof docClick) => void (docClick = fn);
		(document as unknown as Record<string, unknown>).removeEventListener = (_t: string, fn: typeof docClick) => {
			if (docClick === fn) docClick = null;
		};
		const g = createGuides(TEST_GUIDES);
		onScreen = { milestone: el() };
		g.start('add-files');
		g.next();
		expect(g.step).toBe(1);
		// Add files appears and is pressed at once, before the runner has looked again.
		const button = { closest: (sel: string) => (sel === '[data-guide="add-files"]' ? button : null) };
		docClick!({ target: button });
		expect(g.step).toBe(2);
		g.stop();
		expect(docClick).toBeNull();
	});

	it('the_2s_start_only_once_a_slow_page_has_loaded', () => {
		const g = createGuides(TEST_GUIDES);
		// The overlay takes the person to the step's page; the server is slow, so the address
		// (and the page) stay the old ones for a while.
		g.pageLoading(true);
		g.start('add-files');
		vi.advanceTimersByTime(5000);
		expect(g.missing).toBe(false);
		// Loaded: the page and its address change together; the target gets its full 2 s now.
		(location as { pathname: string }).pathname = '/projects/7/versions';
		g.pageLoading(false);
		vi.advanceTimersByTime(MISSING_AFTER_MS - 300);
		expect(g.missing).toBe(false);
		vi.advanceTimersByTime(600);
		expect(g.missing).toBe(true);
		// A load that starts while the note says "missing" hides it until the page is there.
		g.pageLoading(true);
		vi.advanceTimersByTime(300);
		expect(g.missing).toBe(false);
		g.pageLoading(false);
		vi.advanceTimersByTime(MISSING_AFTER_MS + 300);
		expect(g.missing).toBe(true);
		g.stop();
	});

	it('escape_ends_and_returns_focus', () => {
		const g = createGuides(TEST_GUIDES);
		onScreen = { milestone: el() };
		g.start('add-files');
		// The note takes focus while it is open.
		(document as unknown as { activeElement: unknown }).activeElement = el();
		expect(g.onKey({ key: 'Enter' })).toBe(false);
		expect(g.active).toBe('add-files');
		expect(g.onKey({ key: 'Escape' })).toBe(true);
		expect(g.active).toBeNull();
		expect(opener.focus).toHaveBeenCalledTimes(1);
		// Ended: no more polling, nothing else happens.
		vi.advanceTimersByTime(5000);
		expect(g.missing).toBe(false);
	});
});

describe('escape while a walk-through is on screen', () => {
	function escape(key = 'Escape'): Event {
		const e = new Event('keydown', { cancelable: true });
		Object.defineProperty(e, 'key', { value: key });
		return e;
	}

	it('listens_first_in_the_capture_phase', () => {
		const g = createGuides(TEST_GUIDES);
		const win = new EventTarget();
		const add = vi.spyOn(win, 'addEventListener');
		const stopListening = g.listen(win);
		expect(add).toHaveBeenCalledWith('keydown', expect.any(Function), { capture: true });
		stopListening();
	});

	it('escape_ends_only_the_walk_through', () => {
		const g = createGuides(TEST_GUIDES);
		onScreen = { milestone: el() };
		const win = new EventTarget();
		const stopListening = g.listen(win);
		// An open dialog, menu or combobox that closes on Escape too.
		const dialog = vi.fn();
		win.addEventListener('keydown', dialog);

		g.start('add-files');
		const other = escape('Enter');
		win.dispatchEvent(other);
		expect(dialog).toHaveBeenCalledTimes(1); // other keys pass through
		expect(other.defaultPrevented).toBe(false);

		const esc = escape();
		win.dispatchEvent(esc);
		expect(g.active).toBeNull();
		expect(esc.defaultPrevented).toBe(true);
		expect(dialog).toHaveBeenCalledTimes(1); // the dialog never saw it

		// No walk-through: Escape is the page's again.
		win.dispatchEvent(escape());
		expect(dialog).toHaveBeenCalledTimes(2);
		stopListening();
	});
});

describe('steps on another page', () => {
	it('matches_route_ids_without_groups', () => {
		expect(routeMatches('/projects/[id]/versions', '/(app)/projects/[id]/versions')).toBe(true);
		expect(routeMatches('/projects/[id]', '/(app)/projects/[id]/versions')).toBe(false);
		expect(routeMatches('/projects', null)).toBe(false);
	});

	it('fills_the_project_id_from_the_current_page', () => {
		expect(pathFor('/projects/[id]/versions', { id: '42' })).toBe('/projects/42/versions');
		expect(pathFor('/work', {})).toBe('/work');
		// Not in a project: no page to go to.
		expect(pathFor('/projects/[id]', {})).toBeNull();
	});
});
