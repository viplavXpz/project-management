import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('$app/navigation', () => ({ invalidateAll: async () => {} }));
vi.stubGlobal('document', { activeElement: null, addEventListener: () => {}, removeEventListener: () => {} });
const toasts: { text: string; undo?: () => void }[] = [];
vi.mock('$lib/ui/toast.svelte', () => ({ toast: (text: string, o?: { undo?: () => void }) => toasts.push({ text, undo: o?.undo }), dismissDone: () => {} }));

import { createQueue } from '$lib/ui/queue';
import { createRowSave } from './row-save.svelte';

const ok = () => new Response('{}', { status: 200 });
const refused = () => new Response(JSON.stringify({ error: 'has_tasks' }), { status: 422 });
beforeEach(() => void toasts.splice(0));

describe('saving a field of a row', () => {
	it('shows_the_new_value_at_once_and_offers_undo_which_sends_the_old_one', async () => {
		const row = createRowSave(createQueue());
		const sent: string[] = [];
		const how = { send: async (v: string) => (sent.push(v), ok()), done: 'Saved', undo: true };
		const going = row.save('name', 'New', 'Old', how);
		expect(row.now('name', 'Old')).toBe('New');
		expect(await going).toBe('ok');
		expect(row.now('name', 'New')).toBe('New');
		toasts[0].undo!();
		await vi.waitFor(() => expect(sent).toEqual(['New', 'Old']));
	});
	it('a_refusal_shows_the_old_value_and_keeps_the_reason_until_the_next_change', async () => {
		const row = createRowSave(createQueue());
		const out = await row.save('name', 'New', 'Old', { send: async () => refused(), done: 'Saved', undo: true, refused: (why, v) => `${v}: ${why}` });
		expect(out).toBe('refused');
		expect(row.now('name', 'Old')).toBe('Old');
		expect(row.message).toMatch(/^New: .+/);
		expect(toasts).toEqual([]);
		await row.save('kind', 'internal', 'review', { send: async () => ok(), done: 'Saved', undo: true });
		expect(row.message).toBe('');
	});
	it('a_no_to_the_question_changes_nothing_and_says_nothing', async () => {
		const row = createRowSave(createQueue());
		expect(await row.save('name', 'New', 'Old', { send: async () => null, done: 'Saved', undo: true })).toBe('given_up');
		expect([row.now('name', 'Old'), row.message, toasts.length]).toEqual(['Old', '', 0]);
	});
	it('no_undo_where_the_plan_went_back_to_draft', async () => {
		const row = createRowSave(createQueue());
		await row.save('name', 'New', 'Old', { send: async () => ok(), done: 'Saved', undo: false });
		expect(toasts[0].undo).toBe(undefined);
	});
	it('rows_of_one_plan_save_one_after_another', async () => {
		const queue = createQueue();
		const order: string[] = [];
		const slow = { send: async (v: string) => { order.push(`start ${v}`); await new Promise((r) => setTimeout(r, 20)); order.push(`end ${v}`); return ok(); }, done: 'Saved', undo: true };
		await Promise.all([createRowSave(queue).save('a', '1', '0', slow), createRowSave(queue).save('a', '2', '0', slow)]);
		expect(order).toEqual(['start 1', 'end 1', 'start 2', 'end 2']);
	});
});
