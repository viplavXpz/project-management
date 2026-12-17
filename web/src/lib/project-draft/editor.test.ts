import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DraftPreview, ProjectDraft } from './draft';
import { DraftEditor, TYPING_PAUSE_MS } from './editor.svelte';

const base: DraftPreview = {
	ready: false,
	missing: ['company', 'name', 'delivery_date'],
	assumed: [],
	issues: [],
	suggestions: [],
	client_people: [],
	people: [],
	settings: { round_limit: 3, round_mode: 'project', feedback_send_mode: 'any_member', share_by: 'artist', qc_required: false },
	plan: []
};
const answer = (extra: Partial<DraftPreview>) => new Response(JSON.stringify({ ...base, ...extra }), { status: 200 });

/** An editor whose preview route answers each question with `name` echoed back, and records them. */
function setup(respond?: (body: ProjectDraft) => Promise<Response>) {
	const asked: ProjectDraft[] = [];
	const call = vi.fn(async (body: ProjectDraft) => {
		asked.push(body);
		return respond ? respond(body) : answer({ name: body.name ?? undefined });
	});
	return { editor: new DraftEditor(call, {}), asked, call };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('the draft editor', () => {
	it('typing_asks_once_per_pause_and_a_press_asks_at_once', async () => {
		const { editor, asked } = setup();
		for (const name of ['S', 'Sp', 'Spr', 'Spring']) editor.change({ ...editor.draft, name }, { typing: true });
		expect(asked).toHaveLength(0);
		await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS);
		expect(asked.map((a) => a.name)).toEqual(['Spring']);
		expect(editor.preview?.name).toBe('Spring');
		editor.change({ ...editor.draft, template_id: null });
		await vi.advanceTimersByTimeAsync(0);
		expect(asked).toHaveLength(2);
		expect(asked[1].template_id).toBeNull();
	});

	it('an_answer_to_an_older_question_is_dropped', async () => {
		const slow: Record<string, (r: Response) => void> = {};
		const { editor } = setup((body) => new Promise((resolve) => (slow[body.name ?? ''] = resolve)));
		editor.change({ name: 'old' });
		editor.change({ name: 'new' });
		slow.new(answer({ name: 'new' }));
		await vi.advanceTimersByTimeAsync(0);
		slow.old(answer({ name: 'old' }));
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.preview?.name).toBe('new');
		expect(editor.loading).toBe(false);
	});

	it('a_failed_preview_keeps_the_last_one_and_says_it_is_old', async () => {
		let fail = false;
		const { editor } = setup(async (body) => (fail ? new Response('{}', { status: 500 }) : answer({ name: body.name ?? undefined })));
		editor.change({ name: 'A' });
		await vi.advanceTimersByTimeAsync(0);
		fail = true;
		editor.change({ name: 'B' });
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.preview?.name).toBe('A');
		expect(editor.stale).toBe(true);
		fail = false;
		editor.change({ name: 'C' });
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.stale).toBe(false);
	});

	it('client_rows_and_refusals_are_shown_where_the_screen_has_them', async () => {
		const { editor } = setup(async () =>
			answer({ issues: [{ code: 'invalid_identifier', field: 'client_people[0].contact', blocking: true }] })
		);
		editor.change({ client_people: [{ name: '', contact: '' }, { name: 'Riya', contact: 'riya' }] });
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.issuesAt('client_people[1]').map((i) => i.code)).toEqual(['invalid_identifier']);
		expect(editor.issuesAt('client_people[0]')).toEqual([]);
		// Create refused something the preview did not say: shown until the next edit.
		editor.refuse([{ code: 'is_staff', field: 'client_people[0].contact', blocking: true }], [1]);
		expect(editor.issuesAt('client_people[1]').map((i) => i.code)).toEqual(['invalid_identifier', 'is_staff']);
		editor.change({ ...editor.draft, name: 'X' }, { typing: true });
		expect(editor.refused).toEqual([]);
	});

	it('starts_again_from_any_draft', async () => {
		const { editor, asked } = setup();
		const draft: ProjectDraft = { company: { name: 'Kestrel Foods' }, name: 'From the helper', delivery_date: '2027-02-26' };
		editor.load(draft);
		await vi.advanceTimersByTimeAsync(0);
		expect(asked.at(-1)).toMatchObject({ name: 'From the helper', client_people: [] });
		expect(editor.draft).toEqual(draft);
		// The screen's own fields know a new draft came.
		expect(editor.loads).toBe(1);
		// With its preview known, nothing is asked.
		editor.load({ name: 'Known' }, { ...base, name: 'Known' });
		await vi.advanceTimersByTimeAsync(0);
		expect(asked).toHaveLength(1);
		expect(editor.preview?.name).toBe('Known');
	});
});
