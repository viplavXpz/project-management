import { describe, expect, it } from 'vitest';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PLAN6_KEYS, TOPICS, keysFor, parseChange, pathsFor, underPath, type LiveChange } from './topics';

const P = '0193a1f2-0000-7000-8000-000000000001';
const c = (t: LiveChange['t'], p: string | null = P, s: string | null = null): LiveChange => ({ t, p, s });

describe('keysFor', () => {
	it('maps every topic to the D26 keys', () => {
		expect(keysFor(c('comments'))).toEqual(['app:comments', 'app:feedback']);
		for (const t of ['versions', 'review'] as const) {
			expect(keysFor(c(t))).toEqual(
				expect.arrayContaining(['app:versions', 'app:feedback', 'app:client-home', 'app:client-progress'])
			);
		}
		for (const t of ['project', 'planning', 'history'] as const) {
			expect(keysFor(c(t))).toEqual(
				expect.arrayContaining([`app:project:${P}`, `app:history:${P}`, 'app:home', 'app:client-home', 'app:client-progress'])
			);
		}
		for (const t of ['schedule', 'planning', 'work'] as const) {
			expect(keysFor(c(t))).toEqual(expect.arrayContaining(['app:schedule', 'app:work']));
		}
		expect(keysFor(c('notices', null))).toEqual(['app:notices']);
		expect(keysFor(c('access', null))).toEqual([]);
	});

	it('gives every topic an answer and never repeats a key', () => {
		for (const t of TOPICS) {
			const keys = keysFor(c(t));
			expect(new Set(keys).size).toBe(keys.length);
		}
	});

	it('carries the project id only on project-scoped keys', () => {
		const keys = keysFor(c('history', 'abc'));
		expect(keys).toContain('app:project:abc');
		expect(keys).toContain('app:history:abc');
		const none = keysFor(c('planning', null));
		expect(none.some((k) => k.startsWith('app:project:') || k.startsWith('app:history:'))).toBe(false);
		expect(none).toContain('app:home');
	});
});

describe('pathsFor', () => {
	it('refreshes the project pages for project-scoped hints, not for comments or notices', () => {
		expect(pathsFor(c('planning'))).toEqual([`/api/projects/${P}`]);
		expect(pathsFor(c('versions'))).toEqual([`/api/projects/${P}`]);
		expect(pathsFor(c('comments'))).toEqual([]);
		expect(pathsFor(c('notices', null))).toEqual([]);
		expect(pathsFor(c('work', null))).toEqual([]);
	});

	it('matches a path and everything below it only', () => {
		expect(underPath('/api/projects/a', '/api/projects/a')).toBe(true);
		expect(underPath('/api/projects/a/history', '/api/projects/a')).toBe(true);
		expect(underPath('/api/projects/ab', '/api/projects/a')).toBe(false);
	});
});

describe('parseChange', () => {
	it('reads a change and refuses anything else', () => {
		expect(parseChange(JSON.stringify({ t: 'comments', p: P, s: null }))).toEqual({ t: 'comments', p: P, s: null });
		expect(parseChange('{"t":"secrets","p":null,"s":null}')).toBeNull();
		expect(parseChange('not json')).toBeNull();
		expect(parseChange('{"t":"work","p":7}')).toEqual({ t: 'work', p: null, s: null });
	});
});

describe('the pages declare the keys the hints refresh (Plan 6 x 7, ruling 3)', () => {
	// Every `depends()` key a page declares, read from the route sources; a project id in a
	// template literal stands for the hint's project.
	const declared = (() => {
		const root = fileURLToPath(new URL('../../routes', import.meta.url));
		const keys = new Set<string>();
		const walk = (dir: string) => {
			for (const name of readdirSync(dir)) {
				const path = join(dir, name);
				if (statSync(path).isDirectory()) walk(path);
				else if (/\.(ts|svelte)$/.test(name)) {
					const src = readFileSync(path, 'utf8');
					for (const m of src.matchAll(/depends\(\s*[`'"]([^`'"]+)[`'"]\s*\)/g)) {
						keys.add(m[1].replace('${params.id}', P));
					}
				}
			}
		};
		walk(root);
		return keys;
	})();
	// Keys no live hint is meant to refresh (the person's own settings).
	// `app:sales_team`: the team page reloads its reps and covers itself after a change; a role or
	// Takes leads change reaches the person through the `access` hint, which refreshes everything.
	const NOT_LIVE = new Set(['app:notify-settings', 'app:sales_team']);

	it("declares Plan 6's keys and the history page's key", () => {
		for (const k of [...PLAN6_KEYS, `app:history:${P}`, `app:project:${P}`]) {
			expect(declared, k).toContain(k);
		}
	});

	it('refreshes every declared key from some hint', () => {
		// A sales_person hint names its person in `s` (the page's `${params.id}` reads as P here).
		const reachable = new Set([
			...TOPICS.flatMap((t) => keysFor(c(t))),
			...keysFor({ t: 'sales_person', p: null, s: P })
		]);
		for (const k of declared) {
			if (!NOT_LIVE.has(k)) expect(reachable, k).toContain(k);
		}
	});

	it('sales_topics_refresh_their_own_keys', () => {
		expect(keysFor(c('sales_today', null))).toEqual(['app:sales_today']);
		expect(keysFor(c('sales_inbox', null))).toEqual(['app:sales_inbox']);
		expect(keysFor({ t: 'sales_person', p: null, s: 'abc' })).toEqual(['app:sales_person', 'app:sales_person:abc']);
		expect(keysFor(c('sales_calls', null))).toEqual(['app:sales_calls']);
		expect(keysFor(c('sales_board', null))).toEqual(['app:sales_board']);
		expect(pathsFor(c('sales_today', null))).toEqual([]);
		expect(parseChange('{"t":"sales_inbox","p":null,"s":null}')).toEqual({ t: 'sales_inbox', p: null, s: null });
	});
});
