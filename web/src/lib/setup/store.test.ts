import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
import { HIDDEN_KEY, type SetupItem } from './setup';
import { Setup } from './store.svelte';

const google = (done: boolean): SetupItem => ({ id: 'google', label: 'Connect your Google account', done, detail: '', href: '/settings/email', owner_only: false });

function world(answers: (SetupItem[] | null)[]) {
	const kept = new Map<string, string>();
	let reads = 0;
	const s = new Setup({
		read: async () => answers[Math.min(reads++, answers.length - 1)],
		storage: () => ({ getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) })
	});
	return { s, kept, reads: () => reads };
}
const settle = () => new Promise((r) => setTimeout(r, 0));

describe('Setup (the block\'s checklist)', () => {
	it('reads once when the page loads, and again after leaving a Settings page', async () => {
		const w = world([[google(false)], [google(true)]]);
		w.s.start({ person: 'p', preview: false });
		await settle();
		expect(w.reads()).toBe(1);
		expect(w.s.items?.[0].done).toBe(false);
		w.s.moved('/sales/today', '/sales/inbox');
		await settle();
		expect(w.reads()).toBe(1);
		w.s.moved('/settings/email', '/sales/today');
		await settle();
		expect(w.reads()).toBe(2);
		expect(w.s.items?.[0].done).toBe(true);
	});

	it('in a preview, only the first read (R15)', async () => {
		const w = world([[google(false)]]);
		w.s.start({ person: 'p', preview: true });
		w.s.moved('/settings/email', '/sales/today');
		await settle();
		expect(w.reads()).toBe(1);
	});

	it('stopping forgets the answer: the next person on this tab never sees it', async () => {
		const w = world([[google(false)]]);
		const stop = w.s.start({ person: 'p', preview: false });
		await settle();
		stop();
		expect(w.s.items).toBeNull();
	});

	it('never reads before it is started (a client) or after it stopped', async () => {
		const w = world([[google(false)]]);
		w.s.moved('/settings/notifications', '/');
		await settle();
		expect(w.reads()).toBe(0);
		w.s.start({ person: 'p', preview: false })();
		w.s.moved('/settings/notifications', '/');
		await settle();
		expect(w.reads()).toBe(1);
	});

	it('a failed read draws nothing', async () => {
		const w = world([null]);
		w.s.start({ person: 'p', preview: false });
		await settle();
		expect(w.s.items).toBeNull();
	});

	it('the Setup page hands over its answer; an older read never replaces it', async () => {
		const w = world([[google(false)]]);
		w.s.start({ person: 'p', preview: false });
		w.s.give([google(true)]);
		await settle();
		expect(w.s.items?.[0].done).toBe(true);
	});

	it('hiding is kept for this person under xp.setup.hidden', () => {
		const w = world([[]]);
		w.s.start({ person: 'p', preview: false });
		expect(w.s.hidden).toBe(false);
		w.s.setHidden(true);
		expect(w.s.hidden).toBe(true);
		expect(JSON.parse(w.kept.get(HIDDEN_KEY) ?? '[]')).toEqual(['p']);
		w.s.start({ person: 'q', preview: false });
		expect(w.s.hidden).toBe(false);
		w.s.start({ person: 'p', preview: false });
		w.s.setHidden(false);
		expect(w.s.hidden).toBe(false);
	});

	it('in a preview the mark is ignored and never written (M3)', () => {
		const w = world([[]]);
		w.s.start({ person: 'p', preview: false });
		w.s.setHidden(true);
		w.s.start({ person: 'p', preview: true });
		expect(w.s.hidden).toBe(false);
		w.s.setHidden(false);
		expect(JSON.parse(w.kept.get(HIDDEN_KEY) ?? '[]')).toEqual(['p']);
	});
});
