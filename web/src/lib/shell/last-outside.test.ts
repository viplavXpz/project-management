import { describe, expect, it } from 'vitest';
import { LAST_OUTSIDE_KEY, LastOutside } from './last-outside.svelte';

function store(start: Record<string, string> = {}) {
	const data = { ...start };
	return { data, getItem: (k: string) => data[k] ?? null, setItem: (k: string, v: string) => void (data[k] = v) };
}

describe('the last page outside Settings', () => {
	it('remembers pages outside Settings with their query, in this tab', () => {
		const s = store();
		const last = new LastOutside(s);
		expect(last.value).toBeNull();
		last.note('/sales/people?q=kestrel');
		expect(last.value).toBe('/sales/people?q=kestrel');
		expect(s.data[LAST_OUTSIDE_KEY]).toBe('/sales/people?q=kestrel');
		expect(new LastOutside(s).value).toBe('/sales/people?q=kestrel');
	});

	it('ignores Settings and the old settings addresses', () => {
		const last = new LastOutside(store());
		last.note('/projects/abc');
		for (const address of ['/settings', '/settings/people?invite=1', '/admin/people', '/sales/settings/day', '/admin']) last.note(address);
		expect(last.value).toBe('/projects/abc');
	});

	it('works without storage', () => {
		const last = new LastOutside(null);
		last.note('/');
		expect(last.value).toBe('/');
	});
});
