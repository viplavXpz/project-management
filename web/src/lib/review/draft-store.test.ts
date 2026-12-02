import { describe, expect, it } from 'vitest';
import { clearDrafts, keepDraft, keepOpened, keepRoom, openedItems, readDraft, readOpened, readRoom } from './draft-store';

function memory() {
	const m = new Map<string, string>();
	return {
		getItem: (k: string) => m.get(k) ?? null,
		setItem: (k: string, v: string) => void m.set(k, v),
		removeItem: (k: string) => void m.delete(k),
		key: (i: number) => [...m.keys()][i] ?? null,
		get length() {
			return m.size;
		}
	};
}

describe('composer draft kept across sign-in', () => {
	it('keeps the text per version and reads it back', () => {
		const s = memory();
		keepDraft('riya', 'v1', 'Make the logo bigger', s);
		keepDraft('riya', 'v2', 'Other', s);
		expect(readDraft('riya', 'v1', s)).toBe('Make the logo bigger');
		expect(readDraft('riya', 'v2', s)).toBe('Other');
		expect(readDraft('riya', 'v3', s)).toBe('');
	});
	// XSEC-11: the next person signing in on the same tab.
	it('is never shown to another person', () => {
		const s = memory();
		keepDraft('riya', 'v1', 'Private', s);
		expect(readDraft('omar', 'v1', s)).toBe('');
		expect(readDraft('riya', 'v1', s)).toBe('Private');
	});
	it('signing out clears every draft and nothing else', () => {
		const s = memory();
		keepDraft('riya', 'v1', 'One', s);
		keepDraft('riya', 'v2', 'Two', s);
		s.setItem('xp:other', 'kept');
		clearDrafts(s);
		expect(readDraft('riya', 'v1', s)).toBe('');
		expect(readDraft('riya', 'v2', s)).toBe('');
		expect(s.getItem('xp:other')).toBe('kept');
	});
	it('forgets a cleared or blank text', () => {
		const s = memory();
		keepDraft('riya', 'v1', 'text', s);
		keepDraft('riya', 'v1', '   ', s);
		expect(readDraft('riya', 'v1', s)).toBe('');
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
			},
			key: () => {
				throw new Error('no');
			},
			length: 1
		};
		expect(() => keepDraft('riya', 'v1', 'x', broken)).not.toThrow();
		expect(() => clearDrafts(broken)).not.toThrow();
		expect(readDraft('riya', 'v1', broken)).toBe('');
		expect(readDraft('riya', 'v1', null)).toBe('');
	});
});

describe('opened items (S4)', () => {
	it('are remembered on the device, per person, also after signing out', () => {
		const tab = memory();
		const device = memory();
		keepRoom('riya', 'v1', { opened: ['a'], looked: ['x'], fine: [], wanted: {}, approve: [] }, tab);
		keepOpened('riya', 'v1', ['a'], device);
		clearDrafts(tab);
		expect(readRoom('riya', 'v1', tab).opened).toEqual([]);
		expect(readOpened('riya', 'v1', device)).toEqual(['a']);
		expect(readOpened('dev', 'v1', device)).toEqual([]);
		device.setItem('xp:opened:riya:v2', '{"a":1}');
		expect(readOpened('riya', 'v2', device)).toEqual([]);
	});
	it('count an item with a comment of one’s own, never a colleague’s', () => {
		const rows = [
			{ item_id: 'film', mine: true },
			{ item_id: 'bottle', mine: false }
		];
		expect([...openedItems(['still'], rows)].sort()).toEqual(['film', 'still']);
	});
});
