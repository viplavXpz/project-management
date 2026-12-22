import { afterEach, describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
import { confirmState } from '$lib/ui/confirm.svelte';
import { phoneMenuItems } from '../people/phone-menu';
import { askCallingHours, askingFirst, hoursQuestion, needsRead, noteRead, FRESH_MS } from './calling-hours.svelte';
import { phone, resetPhone } from './phone.svelte';

// 23:00 UTC: 04:30 in India. The server says a call may go from 03:30 UTC (09:00 there).
const NIGHT_IN_INDIA = new Date('2026-12-22T23:00:00Z');
const FROM = '2026-12-23T03:30:00Z';
const tom = { name: 'Tom', zone: 'Asia/Kolkata', calls_from: FROM };

afterEach(() => {
	confirmState.current?.resolve(false);
	confirmState.current = null;
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

describe('the calling-hours question', () => {
	it("is asked while the server's calls_from is still to come, with the lead's clock", () => {
		expect(hoursQuestion(tom, NIGHT_IN_INDIA)).toBe('It is 04:30 for Tom. Call anyway?');
		// Inside calling hours, or calling hours switched off: the server sends null.
		expect(hoursQuestion({ ...tom, calls_from: null }, NIGHT_IN_INDIA)).toBeNull();
		// Once it has passed (a page left open), no question.
		expect(hoursQuestion(tom, new Date('2026-12-23T03:31:00Z'))).toBeNull();
		expect(hoursQuestion({ ...tom, calls_from: 'not a time' }, NIGHT_IN_INDIA)).toBeNull();
		// No zone: still asked, without a clock.
		expect(hoursQuestion({ ...tom, zone: null }, NIGHT_IN_INDIA)).toBe('It is outside calling hours for Tom. Call anyway?');
	});

	it('asks with Call anyway and Not now, and answers what was pressed', async () => {
		const asked = askCallingHours(tom, NIGHT_IN_INDIA);
		await vi.waitFor(() => expect(confirmState.current).not.toBeNull());
		expect(confirmState.current).toMatchObject({ title: 'It is 04:30 for Tom. Call anyway?', confirmLabel: 'Call anyway', cancelLabel: 'Not now', confirmTestid: 'call-anyway' });
		confirmState.current!.resolve(false);
		expect(await asked).toBe(false);
		await expect(askCallingHours({ ...tom, calls_from: null }, NIGHT_IN_INDIA)).resolves.toBe(true);
	});

	it('reads a lead not read lately, and never blocks a call on a failed read', async () => {
		const now = NIGHT_IN_INDIA.getTime();
		expect(needsRead({ id: 'p1', name: 'Tom' }, now)).toBe(true);
		noteRead('p1', { zone: 'Asia/Kolkata', calls_from: null }, now);
		expect(needsRead({ id: 'p1', name: 'Tom', calls_from: null }, now)).toBe(false);
		expect(needsRead({ id: 'p1', name: 'Tom', calls_from: null }, now + FRESH_MS + 1)).toBe(true);
		expect(needsRead({ name: 'Tom' }, now)).toBe(false);

		// The Inbox knows no hours: the lead is read, and the server's answer asks.
		const read = vi.fn(async () => new Response(JSON.stringify({ zone: 'Asia/Kolkata', calls_from: FROM }), { status: 200 }));
		vi.stubGlobal('fetch', read);
		confirmState.current = null;
		const asked = askCallingHours({ id: 'p2', name: 'Tom' }, NIGHT_IN_INDIA);
		await vi.waitFor(() => expect(confirmState.current?.title).toBe('It is 04:30 for Tom. Call anyway?'));
		expect(read).toHaveBeenCalledTimes(1);
		confirmState.current!.resolve(true);
		expect(await asked).toBe(true);

		vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 500 })));
		await expect(askCallingHours({ id: 'p3', name: 'Tom' }, NIGHT_IN_INDIA)).resolves.toBe(true);
	});

	it('a second press after a re-read asks with the re-read answer, not the page\'s stale one', async () => {
		vi.useFakeTimers();
		vi.setSystemTime(NIGHT_IN_INDIA);
		// The page read the lead ten minutes ago, inside calling hours then: calls_from null.
		const page = { id: 'p4', name: 'Tom', zone: 'Asia/Kolkata', calls_from: null };
		noteRead('p4', page, NIGHT_IN_INDIA.getTime() - 10 * 60_000);
		const read = vi.fn(async () => new Response(JSON.stringify({ zone: 'Asia/Kolkata', calls_from: FROM }), { status: 200 }));
		vi.stubGlobal('fetch', read);
		confirmState.current = null;
		const first = askCallingHours(page);
		await vi.waitFor(() => expect(confirmState.current?.title).toBe('It is 04:30 for Tom. Call anyway?'));
		confirmState.current!.resolve(false);
		confirmState.current = null;
		expect(await first).toBe(false);
		// A minute later the page still holds calls_from null: the question is asked again, from
		// the re-read, without reading again.
		vi.setSystemTime(NIGHT_IN_INDIA.getTime() + 60_000);
		const second = askCallingHours(page);
		await vi.waitFor(() => expect(confirmState.current?.title).toBe('It is 04:31 for Tom. Call anyway?'));
		expect(read).toHaveBeenCalledTimes(1);
		confirmState.current!.resolve(false);
		expect(await second).toBe(false);
	});

	it('wraps a call item: Not now calls nobody, Call anyway calls', async () => {
		vi.useFakeTimers();
		vi.setSystemTime(NIGHT_IN_INDIA);
		const run = vi.fn();
		const item = askingFirst({ label: 'Call', run }, tom);
		item.run();
		await vi.waitFor(() => expect(confirmState.current).not.toBeNull());
		confirmState.current!.resolve(false);
		confirmState.current = null;
		for (let i = 0; i < 5; i++) await Promise.resolve();
		expect(run).not.toHaveBeenCalled();
		item.run();
		await vi.waitFor(() => expect(confirmState.current?.title).toBe('It is 04:30 for Tom. Call anyway?'));
		confirmState.current!.resolve(true);
		await vi.waitFor(() => expect(run).toHaveBeenCalledTimes(1));
		// A greyed item is left as it is.
		const greyed = { label: 'Call', disabled: true, run };
		expect(askingFirst(greyed, tom)).toBe(greyed);
	});

	it("the number's menu asks before it calls", async () => {
		vi.useFakeTimers();
		vi.setSystemTime(NIGHT_IN_INDIA);
		resetPhone();
		const dial = vi.fn();
		phone.set({ calling: true, countries: ['+91'], dock: 'ready', narrow: false, dial });
		noteRead('p9', { zone: 'Asia/Kolkata', calls_from: FROM });
		const who = { id: 'p9', name: 'Anita Rao', company_name: null, do_not_contact: false, whatsapp_opt_out: false, zone: 'Asia/Kolkata', calls_from: FROM };
		const number = { id: 'ph1', e164: '+919876501234', is_main: true, valid: true };
		const [call] = phoneMenuItems(who, number);
		call.run();
		await vi.waitFor(() => expect(confirmState.current?.title).toBe('It is 04:30 for Anita Rao. Call anyway?'));
		expect(dial).not.toHaveBeenCalled();
		confirmState.current!.resolve(true);
		await vi.waitFor(() => expect(dial).toHaveBeenCalledTimes(1));
	});
});
