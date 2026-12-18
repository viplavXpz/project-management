import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { addRow, changeRow, moveRow, setPeople, type DraftPreview, type ProjectDraft } from './draft';
import { DraftEditor, SAVE_PAUSE_MS, SAVE_RETRY_MS, TYPING_PAUSE_MS, type StoredBody } from './editor.svelte';
import { fillOf, type HelperDraft } from './helper';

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

/** What the server previews of a draft: its own rows, or the template's. */
function previewOf(d: ProjectDraft): Partial<DraftPreview> {
	const rows = d.milestones ?? [
		{ name: 'Modelling', kind: 'internal' as const },
		{ name: 'Lighting', kind: 'internal' as const },
		{ name: 'Final delivery', kind: 'delivery' as const }
	];
	return {
		template: d.milestones ? undefined : { id: 't1', name: 'Product film' },
		plan: rows.map((r) => ({ name: r.name.trim(), kind: r.kind, start: '2027-01-04', end: '2027-01-08', dates_worked_out: true, added: false, people: [] })),
		issues: rows.flatMap((r, i) => (r.name === 'Lighting' ? [{ code: 'nobody_on_milestone', field: `milestones[${i}].people`, blocking: false }] : []))
	};
}

describe('the plan’s rows', () => {
	const start = (respond = async (body: ProjectDraft) => answer(previewOf(body))) =>
		new DraftEditor(async (body) => respond(body), { draft: {}, preview: { ...base, ...previewOf({}) } });

	it('a_row_is_the_same_row_while_it_is_typed_in_and_when_the_answer_comes', async () => {
		const editor = start();
		const keys = editor.rows.map((r) => r.key);
		expect(new Set(keys).size).toBe(3);
		for (const name of ['S', 'Sc', 'Scu']) editor.changePlan(changeRow(editor.draft, editor.preview, 0, { name }), { typing: true });
		// The name is on the screen at once, in the same field.
		expect(editor.rows.map((r) => r.name)).toEqual(['Scu', 'Lighting', 'Final delivery']);
		expect(editor.rows.map((r) => r.key)).toEqual(keys);
		await vi.advanceTimersByTimeAsync(TYPING_PAUSE_MS);
		expect(editor.preview?.plan[0].name).toBe('Scu');
		expect(editor.rows.map((r) => r.key)).toEqual(keys);
	});

	it('a_row_keeps_its_key_its_dates_and_its_problems_when_it_moves', async () => {
		let hold: ((r: Response) => void) | null = null;
		const editor = start((body) => new Promise((resolve) => (hold = () => resolve(answer(previewOf(body))))));
		const [modelling, lighting, delivery] = editor.rows.map((r) => r.key);
		editor.changePlan(addRow(editor.draft, editor.preview, 0));
		editor.changePlan(moveRow(editor.draft, editor.preview, 2, -1));
		// Before the server has answered.
		expect(editor.rows.map((r) => r.key)).toEqual([expect.any(String), lighting, modelling, delivery]);
		expect(editor.rows.map((r) => r.seen?.name)).toEqual([undefined, 'Lighting', 'Modelling', 'Final delivery']);
		expect(editor.issuesAt('milestones[1]').map((i) => i.code)).toEqual(['nobody_on_milestone']);
		expect(editor.issuesAt('milestones[2]')).toEqual([]);
		hold!(new Response());
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.rows.map((r) => r.seen?.name)).toEqual(['', 'Lighting', 'Modelling', 'Final delivery']);
		expect(editor.issuesAt('milestones[1]').map((i) => i.code)).toEqual(['nobody_on_milestone']);
	});

	it('picking_someone_keeps_the_rows_so_an_open_list_stays_open', async () => {
		const editor = start();
		const keys = editor.rows.map((r) => r.key);
		editor.change(setPeople(editor.draft, 0, ['asha'], editor.preview));
		expect(editor.draft.template_id).toBe('t1');
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.rows.map((r) => r.key)).toEqual(keys);
	});

	it('another_template_has_rows_of_its_own', async () => {
		const editor = start();
		const keys = editor.rows.map((r) => r.key);
		editor.change({ ...editor.draft, template_id: 't2' });
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.rows.some((r) => keys.includes(r.key))).toBe(false);
	});
});

describe('the stored draft', () => {
	/** A stored draft on a pretend server, written by the screen (`save`) or by someone else (`other`). */
	function stored(draft: ProjectDraft = { name: 'Spring film', delivery_date: '2027-02-26' }, fields = ['name', 'delivery_date']) {
		const server = { version: 1, draft, fields, fail: 0 };
		const saves: StoredBody[] = [];
		const view = (): HelperDraft => ({
			id: 'd1',
			version: server.version,
			draft: { ...structuredClone(server.draft), helper_draft_id: 'd1' },
			helper_fields: server.fields,
			notes: [],
			preview: { ...base, ...previewOf(server.draft), name: server.draft.name },
			created_at: '2026-12-18T10:00:00Z',
			expires_at: '2026-12-19T10:00:00Z'
		});
		const reply = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
		const store = {
			read: vi.fn(async () => reply(view())),
			save: vi.fn(async (_id: string, body: StoredBody) => {
				if (server.fail) return reply({ error: server.fail === 409 ? 'draft_used' : 'x' }, server.fail);
				if (body.version !== server.version) return reply({ error: 'draft_changed' }, 409);
				saves.push(structuredClone(body));
				Object.assign(server, { version: server.version + 1, draft: body.draft, fields: body.helper_fields });
				return reply({ id: 'd1', version: server.version, expires_at: '' });
			}),
			store: vi.fn(async (body: StoredBody) => {
				Object.assign(server, { version: 1, draft: body.draft, fields: [] });
				return reply({ id: 'd1', version: 1, expires_at: '' }, 201);
			})
		};
		const other = (part: Partial<ProjectDraft>, marks: string[] = server.fields) =>
			Object.assign(server, { version: server.version + 1, draft: { ...server.draft, ...part }, fields: marks });
		const first = view();
		const editor = new DraftEditor(async (body) => answer({ ...previewOf(body), name: body.name ?? undefined }), { draft: first.draft, preview: first.preview, helper: fillOf(first) }, TYPING_PAUSE_MS, store);
		return { editor, server, saves, store, other, view };
	}

	it('edits_are_saved_once_the_person_stops_and_only_what_is_still_the_helpers_is_marked', async () => {
		const { editor, saves } = stored();
		for (const name of ['S', 'Su', 'Summer film']) editor.change({ ...editor.draft, name }, { typing: true });
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(saves).toEqual([{ version: 1, draft: { name: 'Summer film', delivery_date: '2027-02-26', client_people: [] }, helper_fields: ['delivery_date'] }]);
		// Nothing changed: nothing saved.
		expect(await editor.flush()).toBe(true);
		expect(saves).toHaveLength(1);
	});

	it('a_follow_up_is_shown_in_place_with_what_was_typed_meanwhile', async () => {
		const { editor, saves, other } = stored();
		editor.change({ ...editor.draft, name: 'Summer film' }, { typing: true });
		expect(await editor.handOver()).toBe('d1');
		expect(saves).toHaveLength(1);
		// The helper moves the delivery while the person types a note.
		other({ delivery_date: '2027-03-05' }, ['delivery_date']);
		editor.change({ ...editor.draft, brief_note: 'A jar turning' }, { typing: true });
		const keys = editor.rows.map((r) => r.key);
		expect(await editor.refreshFrom('d1')).toBe(true);
		expect(editor.draft).toMatchObject({ name: 'Summer film', delivery_date: '2027-03-05', brief_note: 'A jar turning', helper_draft_id: 'd1' });
		expect(editor.kept).toBe('');
		expect(editor.filled('delivery_date')).toBe(true);
		expect(editor.filled('name')).toBe(false);
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(saves.at(-1)?.draft).toMatchObject({ delivery_date: '2027-03-05', brief_note: 'A jar turning' });
		expect(editor.rows.map((r) => r.key)).toEqual(keys);
		// Another project's draft is not this one.
		expect(await editor.refreshFrom('d2')).toBe(false);
	});

	it('a_save_refused_because_the_draft_changed_puts_both_together_and_says_what_clashed', async () => {
		const { editor, server, other } = stored();
		other({ name: 'Theirs', round_limit: 2 });
		editor.change({ ...editor.draft, name: 'Mine' }, { typing: true });
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(server.draft).toMatchObject({ name: 'Mine', round_limit: 2 });
		expect(editor.draft).toMatchObject({ name: 'Mine', round_limit: 2 });
		expect(editor.kept).toBe('This draft was changed somewhere else too. What you have here was kept: the project name.');
	});

	it('a_save_that_fails_loses_nothing_and_a_used_draft_is_left_alone', async () => {
		const { editor, server, store } = stored();
		server.fail = 500;
		editor.change({ ...editor.draft, name: 'Mine' }, { typing: true });
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(editor.draft.name).toBe('Mine');
		expect(editor.storedId).toBe('d1');
		// It goes again on its own.
		server.fail = 0;
		await vi.advanceTimersByTimeAsync(SAVE_RETRY_MS);
		expect(server.draft.name).toBe('Mine');
		server.fail = 409;
		editor.change({ ...editor.draft, name: 'After' }, { typing: true });
		expect(await editor.flush()).toBe(false);
		expect(editor.storedId).toBeNull();
		const calls = store.save.mock.calls.length;
		editor.change({ ...editor.draft, name: 'More' }, { typing: true });
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(store.save).toHaveBeenCalledTimes(calls);
		expect(editor.draft.name).toBe('More');
	});

	it('leaving_saves_what_is_not_saved_yet_even_after_a_failed_save', async () => {
		const { editor, server } = stored();
		server.fail = 500;
		editor.change({ ...editor.draft, name: 'Mine' }, { typing: true });
		expect(await editor.flush()).toBe(false);
		server.fail = 0;
		editor.load({ name: 'Another' }, { ...base });
		await vi.advanceTimersByTimeAsync(0);
		expect(server.draft.name).toBe('Mine');
		expect(editor.draft.name).toBe('Another');
	});

	it('leaving_while_a_save_runs_does_not_undo_what_someone_else_wrote', async () => {
		const { editor, server, other } = stored();
		other({ delivery_date: '2027-03-05', round_limit: 2 });
		editor.change({ ...editor.draft, name: 'Mine' }, { typing: true });
		void editor.flush();
		editor.destroy();
		await vi.advanceTimersByTimeAsync(SAVE_RETRY_MS);
		expect(server.draft).toMatchObject({ name: 'Mine', delivery_date: '2027-03-05', round_limit: 2 });
	});

	it('someone_picked_here_stays_on_their_milestone_when_the_plan_changed_there', async () => {
		const { editor, server, other } = stored({ name: 'A' });
		other({
			template_id: 't1',
			milestones: [
				{ name: 'Modelling', kind: 'internal' },
				{ name: 'Retopo', kind: 'internal' },
				{ name: 'Lighting', kind: 'internal' },
				{ name: 'Final delivery', kind: 'delivery' }
			]
		});
		editor.change(setPeople(editor.draft, 1, ['neha'], editor.preview));
		await vi.advanceTimersByTimeAsync(SAVE_PAUSE_MS);
		expect(server.draft.milestones?.map((m) => [m.name, m.people ?? []])).toEqual([
			['Modelling', []],
			['Retopo', []],
			['Lighting', ['neha']],
			['Final delivery', []]
		]);
		expect(editor.kept).toBe('');
	});

	it('a_page_begun_by_hand_is_handed_to_the_helper_and_an_empty_one_is_not', async () => {
		const { store } = stored();
		const editor = new DraftEditor(async () => answer({}), { draft: { client_people: [{ name: '', contact: '' }] } }, TYPING_PAUSE_MS, store);
		expect(await editor.handOver()).toBeNull();
		expect(store.store).not.toHaveBeenCalled();
		editor.change({ ...editor.draft, name: 'By hand', client_people: [{ name: 'Riya', contact: 'riya@kestrel.example' }] });
		expect(await editor.handOver()).toBe('d1');
		expect(store.store.mock.calls[0][0]).toMatchObject({ draft: { name: 'By hand', client_people: [{ name: 'Riya', contact: 'riya@kestrel.example' }] } });
		// Not the helper's until it has changed it.
		expect(editor.draft.helper_draft_id).toBeUndefined();
	});

	it('people_stay_with_their_row_when_the_helper_changes_the_plan', async () => {
		const { editor, other } = stored({
			name: 'A',
			milestones: [
				{ name: 'Modelling', kind: 'internal', people: ['asha'] },
				{ name: 'Final delivery', kind: 'delivery' }
			]
		});
		const [modelling] = editor.rows.map((r) => r.key);
		other({
			milestones: [
				{ name: 'Brief', kind: 'internal' },
				{ name: 'Modelling', kind: 'internal', people: ['asha', 'neha'] },
				{ name: 'Final delivery', kind: 'delivery' }
			]
		});
		await editor.refreshFrom('d1');
		expect(editor.rows.map((r) => r.name)).toEqual(['Brief', 'Modelling', 'Final delivery']);
		expect(editor.rows[1].key).toBe(modelling);
		editor.change(setPeople(editor.draft, 0, ['kim']));
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.rows.map((r) => r.seen?.name)).toEqual(['Brief', 'Modelling', 'Final delivery']);
	});
});
