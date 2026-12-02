import { describe, expect, it } from 'vitest';
import { keepDraft, readDraft } from './draft-store';

function memory() {
	const m = new Map<string, string>();
	return {
		getItem: (k: string) => m.get(k) ?? null,
		setItem: (k: string, v: string) => void m.set(k, v),
		removeItem: (k: string) => void m.delete(k)
	};
}

describe('composer draft kept across sign-in', () => {
	it('keeps the text per version and reads it back', () => {
		const s = memory();
		keepDraft('v1', 'Make the logo bigger', s);
		keepDraft('v2', 'Other', s);
		expect(readDraft('v1', s)).toBe('Make the logo bigger');
		expect(readDraft('v2', s)).toBe('Other');
		expect(readDraft('v3', s)).toBe('');
	});
	it('forgets a cleared or blank text', () => {
		const s = memory();
		keepDraft('v1', 'text', s);
		keepDraft('v1', '   ', s);
		expect(readDraft('v1', s)).toBe('');
	});
	it('never throws when storage is missing or broken', () => {
		const broken = {
			getItem: () => {
				throw new Error('no');
			},
			setItem: () => {
				throw new Error('no');
			},
			removeItem: () => {
				throw new Error('no');
			}
		};
		expect(() => keepDraft('v1', 'x', broken)).not.toThrow();
		expect(readDraft('v1', broken)).toBe('');
		expect(readDraft('v1', null)).toBe('');
	});
});
