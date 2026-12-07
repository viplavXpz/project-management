import { describe, expect, it } from 'vitest';
import { projectTabs } from './tabs';

const labels = (tabs: { label: string }[]) => tabs.map((t) => t.label);

describe('projectTabs', () => {
	it('lists the studio tabs in order with their addresses', () => {
		const tabs = projectTabs('p1', '/projects/p1', 'studio');
		expect(labels(tabs)).toEqual(['Overview', 'Versions', 'Files', 'History', 'People']);
		expect(tabs.map((t) => t.href)).toEqual([
			'/projects/p1',
			'/projects/p1/versions',
			'/projects/p1/files',
			'/projects/p1/history',
			'/projects/p1/people'
		]);
	});

	it('leaves Versions out for the client, who reaches versions from the overview', () => {
		const tabs = projectTabs('p1', '/projects/p1/files', 'client');
		expect(labels(tabs)).toEqual(['Overview', 'Files', 'History', 'People']);
	});

	it('marks the tab of the current path', () => {
		const current = (path: string, side: 'studio' | 'client' = 'studio') =>
			projectTabs('p1', path, side).filter((t) => t.current).map((t) => t.label);
		expect(current('/projects/p1')).toEqual(['Overview']);
		expect(current('/projects/p1/files')).toEqual(['Files']);
		expect(current('/projects/p1/history')).toEqual(['History']);
		expect(current('/projects/p1/people')).toEqual(['People']);
		expect(current('/projects/p1/versions')).toEqual(['Versions']);
		expect(current('/projects/p1/versions/v9')).toEqual(['Versions']);
		expect(current('/projects/p1/files', 'client')).toEqual(['Files']);
	});

	it('ignores a query, a hash and a trailing slash', () => {
		const current = (path: string) => projectTabs('p1', path, 'studio').filter((t) => t.current).map((t) => t.label);
		expect(current('/projects/p1?open=people')).toEqual(['Overview']);
		expect(current('/projects/p1/history/')).toEqual(['History']);
		expect(current('/projects/p1/files#finals')).toEqual(['Files']);
	});

	it('does not mix up projects whose ids start the same', () => {
		expect(projectTabs('p1', '/projects/p10/files', 'studio').some((t) => t.current)).toBe(false);
	});

	it('drops the tabs a person may not use', () => {
		expect(labels(projectTabs('p1', '/projects/p1', 'studio', { versions: false }))).toEqual(['Overview', 'Files', 'History', 'People']);
		expect(labels(projectTabs('p1', '/projects/p1', 'client', { people: false }))).toEqual(['Overview', 'Files', 'History']);
	});

	it('encodes the id', () => {
		expect(projectTabs('a b', '/x', 'studio')[0].href).toBe('/projects/a%20b');
	});
});
