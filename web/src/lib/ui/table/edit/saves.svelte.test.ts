import { describe, expect, it } from 'vitest';
import { Declined, type SaveRequest, Saves, isDeclined } from './saves.svelte';

type Said = { text: string; how: unknown };
function setup(refuse: (value: string, n: number) => string | null = () => null) {
	const said: Said[] = [];
	const screen = { value: 'New lead' };
	const sent: string[] = [];
	const saves = new Saves((text, how) => void said.push({ text, how }));
	const req = (after: string): SaveRequest<string> => ({
		key: 'p1:status',
		label: 'Status',
		before: screen.value,
		after,
		show: after,
		showBefore: screen.value,
		apply: (v) => void (screen.value = v),
		write: async (v) => {
			sent.push(v);
			const no = refuse(v, sent.length);
			if (no) throw new Error(no);
		}
	});
	return { saves, said, screen, sent, req };
}

describe('Saves', () => {
	it('shows the change at once, writes it, and toasts it with Undo', async () => {
		const { saves, said, screen, sent, req } = setup();
		const done = saves.save(req('Call back'));
		expect(screen.value).toBe('Call back');
		expect(saves.isPending('p1:status')).toBe(true);
		expect(await done).toBe(true);
		expect(sent).toEqual(['Call back']);
		expect(saves.isPending('p1:status')).toBe(false);
		expect(said).toHaveLength(1);
		expect(said[0].text).toBe('Status: Call back');
		expect(typeof (said[0].how as { undo: unknown }).undo).toBe('function');
	});

	it("puts the old value back with the server's sentence when it refuses", async () => {
		const { saves, said, screen, req } = setup(() => 'A closing reason is needed.');
		expect(await saves.save(req('Not interested'))).toBe(false);
		expect(screen.value).toBe('New lead');
		expect(saves.errors['p1:status']).toBe('A closing reason is needed.');
		expect(said[0].text).toContain('A closing reason is needed.');
		expect(said[0].how).toBe('error');
		expect(saves.isPending('p1:status')).toBe(false);
	});

	it('Undo is a second, opposite save', async () => {
		const { saves, said, screen, sent, req } = setup();
		await saves.save(req('Call back'));
		const undo = (said[0].how as { undo: () => void }).undo;
		undo();
		await Promise.resolve();
		await new Promise((r) => setTimeout(r, 0));
		expect(sent).toEqual(['Call back', 'New lead']);
		expect(screen.value).toBe('New lead');
		expect(said[1].text).toBe('Status: put back to New lead');
	});

	it('a refused Undo leaves the new value on screen and says why', async () => {
		const { saves, said, screen, req } = setup((_v, n) => (n === 2 ? 'This lead changed since. Nothing was put back.' : null));
		const r = req('Call back');
		await saves.save(r);
		expect(await saves.undo(r)).toBe(false);
		expect(screen.value).toBe('Call back');
		expect(said[1].how).toBe('error');
		expect(saves.errors['p1:status']).toContain('changed since');
	});

	it('queues a second edit of a cell that is still saving and sends it after the first', async () => {
		const { saves, sent, screen, req } = setup();
		const first = saves.save(req('A'));
		const second = saves.save(req('B'));
		expect(await first).toBe(true);
		expect(await second).toBe(true);
		expect(sent).toEqual(['A', 'B']);
		expect(screen.value).toBe('B');
	});

	it('an Undo writes the values captured at the save, so the page can send the row as the server last answered it', async () => {
		const seen: string[] = [];
		let version = 1;
		const saves = new Saves(() => {});
		const said: { undo?: () => void }[] = [];
		const saves2 = new Saves((_t, how) => void said.push(how as { undo?: () => void }));
		let screen = 'x';
		const r = { key: 'k', label: 'L', before: 'x', after: 'y', show: 'y', apply: (v: string) => void (screen = v), write: async (v: string) => void seen.push(`${v}@v${version}`) };
		await saves2.save(r);
		version = 2; // someone else changed the row: the page's write for Undo reads its own captured version
		said[0].undo?.();
		await new Promise((res) => setTimeout(res, 0));
		expect(seen).toEqual(['y@v1', 'x@v2']);
		void saves;
	});

	it('clears the error line when the cell is edited again', async () => {
		const { saves, req } = setup((v) => (v === 'bad' ? 'No.' : null));
		await saves.save(req('bad'));
		expect(saves.errors['p1:status']).toBe('No.');
		await saves.save(req('good'));
		expect(saves.errors['p1:status']).toBeUndefined();
	});

	it('uses a plain sentence when the failure has no message', async () => {
		const { saves, said, req } = setup();
		const r = req('x');
		r.write = async () => {
			throw new Error('');
		};
		await saves.save(r);
		expect(said[0].text).toContain('could not be saved');
	});
});

describe('a save called off', () => {
	it('goes back quietly: no error, no toast', async () => {
		const said: { text: string }[] = [];
		const saves = new Saves((text) => void said.push({ text }));
		const screen = { value: 'Ravi Rep' };
		const ok = await saves.save({
			key: 'p1:owner',
			label: 'Rep',
			before: 'Ravi Rep',
			after: 'Rina Rep',
			show: 'Rina Rep',
			apply: (v) => void (screen.value = v),
			write: async () => {
				throw new Declined();
			}
		});
		expect(ok).toBe(false);
		expect(screen.value).toBe('Ravi Rep');
		expect(said).toEqual([]);
		expect(saves.errors['p1:owner']).toBeUndefined();
		expect(saves.isPending('p1:owner')).toBe(false);
		expect(isDeclined(new Error('no'))).toBe(false);
		expect(isDeclined({ declined: true })).toBe(true);
	});
});
