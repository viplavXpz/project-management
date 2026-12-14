import { beforeEach, describe, expect, it } from 'vitest';
import { KEEP_MS, dropKept, keep, kept } from './wrapup-keep';
import { wrapUp } from './wrapup.svelte';

/** A stand-in for `localStorage`. */
function memory(): Storage {
	const m = new Map<string, string>();
	return {
		get length() {
			return m.size;
		},
		clear: () => m.clear(),
		getItem: (k) => m.get(k) ?? null,
		key: (i) => [...m.keys()][i] ?? null,
		removeItem: (k) => void m.delete(k),
		setItem: (k, v) => void m.set(k, String(v))
	};
}

const T = Date.parse('2026-12-09T10:00:00Z');

describe('a phone call waiting to be wrapped up is kept in the browser', () => {
	it('kept_per_user_and_read_back', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone', name: 'Sana Iqbal' }, T);
		expect(kept(s, 'u1', T + 60_000)).toEqual({ pending: { personId: 'p1', source: 'phone', name: 'Sana Iqbal' }, expired: false });
		// Another person signed in on this browser does not get it.
		expect(kept(s, 'u2', T)).toBeNull();
	});

	it('a kept phone wrap-up brings its key back after a reload', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone', key: 'k-42' }, T);
		expect(kept(s, 'u1', T + 1000)?.pending.key).toBe('k-42');
	});

	it('only_a_phone_call_is_kept_the_server_reopens_browser_calls', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', callId: 'c1', source: 'browser' }, T);
		expect(kept(s, 'u1', T)).toBeNull();
	});

	it('an_old_one_is_reported_once_and_dropped', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone', name: 'Sana Iqbal' }, T);
		const old = kept(s, 'u1', T + KEEP_MS + 1);
		expect(old?.expired).toBe(true);
		expect(old?.pending.name).toBe('Sana Iqbal');
		expect(kept(s, 'u1', T + KEEP_MS + 2)).toBeNull();
	});

	it('cleared_when_saved_and_unreadable_data_is_ignored', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone' }, T);
		dropKept(s, 'u1');
		expect(kept(s, 'u1', T)).toBeNull();
		s.setItem('xp.sales.wrapup.u1', '{not json');
		expect(kept(s, 'u1', T)).toBeNull();
	});
});

describe('the wrap-up state remembers a phone call across a reload', () => {
	beforeEach(() => {
		wrapUp.remember(null, '');
		wrapUp.close();
	});

	it('opening_keeps_it_and_saving_clears_it', () => {
		const s = memory();
		wrapUp.remember(s, 'u1', T);
		wrapUp.open({ personId: 'p1', source: 'phone', name: 'Sana Iqbal' });
		expect(kept(s, 'u1', T)?.pending.personId).toBe('p1');
		wrapUp.close();
		expect(kept(s, 'u1', T)).toBeNull();
	});

	it('a_reload_brings_the_card_back', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone', name: 'Sana Iqbal' }, T);
		// A fresh page: nothing pending in memory.
		expect(wrapUp.pending).toBeNull();
		const r = wrapUp.remember(s, 'u1', T + 5 * 60_000);
		expect(r).toEqual({ restored: true, expired: null });
		expect(wrapUp.pending).toEqual({ personId: 'p1', source: 'phone', name: 'Sana Iqbal' });
	});

	it('a_too_old_call_is_named_not_restored', () => {
		const s = memory();
		keep(s, 'u1', { personId: 'p1', source: 'phone', name: 'Sana Iqbal' }, T);
		const r = wrapUp.remember(s, 'u1', T + KEEP_MS + 1);
		expect(r).toEqual({ restored: false, expired: { personId: 'p1', source: 'phone', name: 'Sana Iqbal' } });
		expect(wrapUp.pending).toBeNull();
	});
});
