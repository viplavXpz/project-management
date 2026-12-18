import { describe, expect, it, vi } from 'vitest';
import { pageContext } from './context';
import { Assistant, type AssistantDeps } from './store.svelte';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

/** A store whose API answers each chat call with the next reply, and records what it was sent. */
function setup(replies: unknown[]) {
	const sent: { path: string; body: any }[] = [];
	const queue = [...replies];
	const deps: AssistantDeps = {
		call: vi.fn(async (_m, path, body) => {
			sent.push({ path, body });
			if (path.endsWith('/status')) return json({ available: true });
			return json(queue.shift());
		}),
		context: () => ({ route: '/', title: 'Home', guides: [] }),
		startGuide: vi.fn(() => true)
	};
	return { store: new Assistant(deps), sent, deps };
}

const say = (reply: string, history: unknown[]) => ({ reply, history });

describe('the conversation', () => {
	it('history_is_kept_per_tab_and_cleared_on_sign_out', async () => {
		const first = setup([
			say('Use Versions.', [
				{ role: 'user', text: 'where are files' },
				{ role: 'model', text: 'Use Versions.' }
			]),
			say('Yes.', [{ role: 'user', text: 'and the brief?' }]),
			say('Fresh.', [])
		]);
		await first.store.refreshStatus();
		expect(first.store.available).toBe(true);
		await first.store.send('where are files');
		await first.store.send('and the brief?');
		// What the API gave back is sent with the next question; the panel shows both turns.
		const chats = first.sent.filter((s) => s.path.endsWith('/chat'));
		expect(chats[0].body.history).toEqual([]);
		expect(chats[1].body.history).toEqual([
			{ role: 'user', text: 'where are files' },
			{ role: 'model', text: 'Use Versions.' }
		]);
		expect(first.store.turns.map((t) => [t.role, t.text])).toEqual([
			['user', 'where are files'],
			['model', 'Use Versions.'],
			['user', 'and the brief?'],
			['model', 'Yes.']
		]);

		// Another tab has its own conversation: nothing is shared or stored.
		const other = setup([say('Hi.', [])]);
		await other.store.refreshStatus();
		expect(other.store.turns).toEqual([]);

		// Sign-out forgets everything, and the next question starts with an empty history.
		first.store.clear();
		expect(first.store.turns).toEqual([]);
		expect(first.store.shown).toBe(false);
		expect(first.store.available).toBe(false);
		await first.store.refreshStatus();
		await first.store.send('who am I');
		const afterOut = first.sent.filter((s) => s.path.endsWith('/chat')).at(-1)!;
		expect(afterOut.body.history).toEqual([]);
		expect(first.store.turns.map((t) => t.text)).toEqual(['who am I', 'Fresh.']);
	});

	it('a question after sign-out starts with no history, and a late answer is dropped', async () => {
		let release!: (r: Response) => void;
		const bodies: any[] = [];
		const deps: AssistantDeps = {
			call: vi.fn((_m, path, body) => {
				if (path.endsWith('/status')) return Promise.resolve(json({ available: true }));
				bodies.push(body);
				return bodies.length === 1
					? new Promise<Response>((r) => (release = r))
					: Promise.resolve(json(say('New.', [])));
			}),
			context: () => ({ route: '/', title: 'Home', guides: [] }),
			startGuide: () => true
		};
		const store = new Assistant(deps);
		await store.refreshStatus();
		const pending = store.send('hello');
		store.clear();
		release(json(say('Old answer', [{ role: 'user', text: 'hello' }])));
		await pending;
		expect(store.turns).toEqual([]);
		await store.refreshStatus();
		await store.send('again');
		expect(bodies[1].history).toEqual([]);
	});

	it('does nothing while the helper is not available', async () => {
		const { store, sent } = setup([]);
		store.open();
		expect(store.shown).toBe(false);
		expect(await store.send('hi')).toBe(false);
		expect(sent).toEqual([]);
	});

	it('says so when the server fails, and drops the failed question', async () => {
		const deps: AssistantDeps = {
			call: async (_m, path) => (path.endsWith('/status') ? json({ available: true }) : json({}, 500)),
			context: () => ({ route: '/', title: 'Home', guides: [] }),
			startGuide: () => true
		};
		const store = new Assistant(deps);
		await store.refreshStatus();
		await store.send('hi');
		// The failed question is dropped, so a retry does not show it twice.
		expect(store.turns.map((t) => t.role)).toEqual(['model']);
		expect(store.turns[0].failed).toBe(true);
		expect(store.busy).toBe(false);
	});

	it('Show me closes the panel and starts the walk-through', async () => {
		const { store, deps } = setup([
			{ reply: 'Here.', guide: { id: 'add-files', title: 'Add files' }, history: [] }
		]);
		await store.refreshStatus();
		store.open();
		await store.send('how do I add files');
		expect(store.turns[1].guide).toEqual({ id: 'add-files', title: 'Add files' });
		expect(store.showMe('add-files')).toBe(true);
		expect(store.shown).toBe(false);
		expect(deps.startGuide).toHaveBeenCalledWith('add-files');
	});
});

describe('the page context', () => {
	it('context_has_route_project_and_allowed_guides', () => {
		const lead = { side: 'studio', studio_caps: ['project.view'], project_caps: { p1: ['version.upload'] } };
		const ctx = pageContext({
			route: '/projects/[id]/versions',
			params: { id: 'p1' },
			data: { project: { name: 'Alpha' } },
			who: lead
		});
		expect(ctx.route).toBe('/projects/[id]/versions');
		expect(ctx.projectId).toBe('p1');
		expect(ctx.title).toBe('Alpha · Versions');
		expect(ctx.guides.length).toBeGreaterThan(0);
		for (const g of ctx.guides) expect(Object.keys(g).sort()).toEqual(['id', 'title', 'when']);

		// A person with no rights is offered only the walk-throughs that need none.
		const nobody = pageContext({ route: '/my-work', params: {}, data: {}, who: { side: 'studio', studio_caps: [] } });
		expect(nobody.projectId).toBeUndefined();
		expect(nobody.title).toBe('My work');
		expect(nobody.guides.length).toBeLessThan(ctx.guides.length);
	});

	it('a project overview and an unknown page have plain titles', () => {
		expect(pageContext({ route: '/projects/[id]', params: { id: 'x' }, data: { project: { name: 'Beta' } }, who: null }).title).toBe(
			'Beta · Overview'
		);
		expect(pageContext({ route: null, params: {}, data: {}, who: null }).title).toBe('Home');
	});
});

describe('a drafted project', () => {
	it('is handed over by its id, and the draft stays in the conversation sent back', async () => {
		const draft = { id: 'd1', href: '/projects/new?draft=d1', ready: true, missing: [] };
		const { store, sent } = setup([
			{ reply: 'Drafted. Review it and press Create.', draft, history: [{ role: 'user', text: 'set up Spring film' }, { role: 'draft', id: 'd1' }] },
			say('Done.', [])
		]);
		await store.refreshStatus();
		await store.send('set up Spring film');
		const turn = store.turns[store.turns.length - 1];
		expect(turn.draft).toEqual(draft);
		expect(turn.draft?.href).toBe('/projects/new?draft=d1');
		await store.send('thanks');
		const chats = sent.filter((s) => s.path.endsWith('/chat'));
		expect(chats[1].body.history).toEqual([{ role: 'user', text: 'set up Spring film' }, { role: 'draft', id: 'd1' }]);
	});

	it('one changed again is handed over once, by the newest answer', async () => {
		const draft = { id: 'd1', href: '/projects/new?draft=d1', ready: true, missing: [] };
		const { store } = setup([
			{ reply: 'Drafted.', draft, history: [] },
			{ reply: 'Moved to 5 March.', draft, history: [] },
			{ reply: 'Another one.', draft: { ...draft, id: 'd2', href: '/projects/new?draft=d2' }, history: [] }
		]);
		await store.refreshStatus();
		for (const q of ['set up Spring film', 'deliver 5 March', 'another project']) await store.send(q);
		const made = store.turns.filter((t) => t.draft);
		expect(made.map((t) => store.changedSince(t))).toEqual([true, false, false]);
	});

	it('on the Create screen, the draft there is saved, named and shown in place', async () => {
		const draft = { id: 'd1', href: '/projects/new?draft=d1', ready: true, missing: [] };
		const { store, sent } = setup([{ reply: 'Moved.', draft, history: [] }, say('Elsewhere.', [])]);
		await store.refreshStatus();
		const drafted = vi.fn(async () => true);
		const leave = store.onScreen({ ready: async () => 'd1', drafted });
		await store.send('deliver 5 March');
		const chat = () => sent.filter((s) => s.path.endsWith('/chat')).at(-1)!;
		expect(chat().body.context).toMatchObject({ route: '/', draftId: 'd1' });
		expect(drafted).toHaveBeenCalledWith(draft);
		expect(store.turns.at(-1)?.onPage).toBe(true);
		// Away from it, no draft is named.
		leave();
		await store.send('what is on my plate');
		expect(chat().body.context.draftId).toBeUndefined();
	});
});
