import { describe, expect, it } from 'vitest';
import {
	addLabel,
	allTickable,
	defaultTargets,
	defaultTicks,
	pendingItems,
	pickDraft,
	neutralNames,
	progressSentence,
	targetProblems,
	type FixOption
} from './add-files';

describe('neutralNames', () => {
	it('numbers from 1 and continues after the milestone own items', () => {
		expect(neutralNames(2, [])).toEqual(['Item 1', 'Item 2']);
		expect(neutralNames(2, ['Hero 16:9', 'item 3'])).toEqual(['Item 4', 'Item 5']);
	});
});

describe('defaultTargets', () => {
	const slots = [
		{ id: 's1', name: 'Hero 16:9' },
		{ id: 's2', name: 'Teaser' }
	];
	it('never uses the file name as an item name', () => {
		const t = defaultTargets([{ name: 'meera_final_v3.mov' }, { name: 'x.png' }], []);
		expect(t).toEqual([
			{ kind: 'new', name: 'Item 1' },
			{ kind: 'new', name: 'Item 2' }
		]);
	});
	it('one file and one item: the usual fix replaces it', () => {
		expect(defaultTargets([{ name: 'cap.png' }], [slots[0]])).toEqual([{ kind: 'replace', slotId: 's1', slotName: 'Hero 16:9' }]);
	});
	it('a file named after an item replaces it, once each', () => {
		const t = defaultTargets([{ name: 'teaser_v2.mp4' }, { name: 'teaser_v3.mp4' }], slots);
		expect(t[0]).toEqual({ kind: 'replace', slotId: 's2', slotName: 'Teaser' });
		expect(t[1]).toEqual({ kind: 'new', name: 'Item 1' });
	});
	it('Replace on an item: the first file goes there', () => {
		expect(defaultTargets([{ name: 'a.mov' }], slots, slots[1])[0]).toEqual({ kind: 'replace', slotId: 's2', slotName: 'Teaser' });
	});
});

describe('targetProblems', () => {
	it('refuses empty, duplicate, held and double-replace', () => {
		expect(
			targetProblems(
				[
					{ kind: 'new', name: '' },
					{ kind: 'new', name: 'Same' },
					{ kind: 'new', name: 'same' },
					{ kind: 'new', name: 'Hero' },
					{ kind: 'replace', slotId: 'a', slotName: 'A' },
					{ kind: 'replace', slotId: 'a', slotName: 'A' }
				],
				['Hero']
			).map((x) => x !== null)
		).toEqual([true, false, true, true, false, true]);
	});
});

describe('fixes', () => {
	const fixes: FixOption[] = [
		{ id: 'a', body: 'x', done: true },
		{ id: 'b', body: 'y', done: false },
		{ id: 'c', body: 'z', done: true, waiting: true }
	];
	it('ticks only what was marked Done and not waiting', () => {
		expect(defaultTicks(fixes)).toEqual(['a']);
		expect(allTickable(fixes)).toEqual(['a', 'b']);
	});
	it('the button names its result', () => {
		expect(addLabel('Draft 2', 1, 8)).toBe('Add Draft 2, 1 of 8 fixed');
		expect(addLabel('Draft 2', 0, 0)).toBe('Add Draft 2');
		expect(progressSentence('Draft 2', 1, 34)).toBe('Draft 2 is uploading, 34%');
	});
});

describe('pickDraft: where new files go', () => {
	const v = (number: number, o: Partial<{ ever_shared: boolean; released_at: string | null; share_pending: object | null; items: unknown[] }> = {}) => ({
		id: `v${number}`,
		number,
		ever_shared: false,
		released_at: null,
		share_pending: null,
		items: [] as unknown[],
		...o
	});
	it('uses the draft nobody has shared', () => {
		const r = pickDraft([v(2), v(1, { ever_shared: true, items: [1] })]);
		expect(r.draft?.id).toBe('v2');
		expect(r.waiting).toBeNull();
	});
	it('starts the next draft, with the items of the last version, after a share', () => {
		const r = pickDraft([v(1, { ever_shared: true, items: [1] })]);
		expect(r.draft).toBeNull();
		expect(r.source?.id).toBe('v1');
		expect(r.nextNumber).toBe(2);
	});
	it('never picks a draft whose share is waiting: the server refuses files for it', () => {
		const r = pickDraft([v(1, { share_pending: { due_at: 'x' }, items: [1] })]);
		expect(r.draft).toBeNull();
		expect(r.source?.id).toBe('v1');
		expect(r.nextNumber).toBe(2);
		expect(r.waiting?.id).toBe('v1');
	});
	it('says nothing is waiting when nothing is', () => {
		expect(pickDraft([]).waiting).toBeNull();
		expect(pickDraft([]).nextNumber).toBe(1);
	});
});

describe('pendingItems: what is still on its way', () => {
	it('leaves out files that arrived and files that failed', () => {
		const items = [{ state: 'uploading' }, { state: 'processing' }, { state: 'ready' }, { state: 'failed' }, { state: 'queued' }];
		expect(pendingItems(items).map((i) => i.state)).toEqual(['uploading', 'queued']);
	});
});
