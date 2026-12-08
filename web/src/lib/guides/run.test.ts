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
}
function el(): FakeEl {
	let listeners: (() => void)[] = [];
	return {
		focus: vi.fn(),
		isConnected: true,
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
