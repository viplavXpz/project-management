import { afterEach, describe, expect, it, vi } from 'vitest';
import { confirmState } from '$lib/ui/confirm.svelte';
import { phoneMenuItems } from '../people/phone-menu';
import { countryOfPhone } from '../people/local-time';
import { askCallingHours, askingFirst, callingHours, hoursQuestion, leadClock, setCallingHours } from './calling-hours.svelte';
import { phone, resetPhone } from './phone.svelte';

// 23:00 UTC: 04:30 in India, 23:00 in London, 18:00 in New York.
const NIGHT_IN_INDIA = new Date('2026-12-22T23:00:00Z');

afterEach(() => {
	confirmState.current?.resolve(false);
	setCallingHours(true);
	vi.useRealTimers();
});

describe("the lead's clock", () => {
	it('reads the stored zone, else the country, else the number', () => {
		expect(leadClock({ name: 'A', time_zone: 'Europe/London', country: 'IN' }, NIGHT_IN_INDIA)).toEqual({ zone: 'Europe/London', time: '23:00' });
		expect(leadClock({ name: 'A', country: 'IN' }, NIGHT_IN_INDIA).time).toBe('04:30');
		expect(leadClock({ name: 'A', e164: '+12125550123' }, NIGHT_IN_INDIA)).toEqual({ zone: 'America/New_York', time: '18:00' });
		expect(leadClock({ name: 'A' }, NIGHT_IN_INDIA)).toEqual({ zone: null, time: '' });
	});

	it('knows the country of a number by its code', () => {
		expect(countryOfPhone('+91 98201 44718')).toBe('IN');
		expect(countryOfPhone('+971501234567')).toBe('AE');
		expect(countryOfPhone('+447400123456')).toBe('GB');
		expect(countryOfPhone('+3531234567')).toBe('IE');
		expect(countryOfPhone('09820144718')).toBeNull();
		expect(countryOfPhone(null)).toBeNull();
	});
});

describe('the calling-hours question', () => {
	it('is asked outside 9:00 to 19:00 in the lead\'s time only', () => {
		expect(hoursQuestion({ name: 'Tom', country: 'IN' }, NIGHT_IN_INDIA)).toBe('It is 04:30 for Tom. Call anyway?');
		expect(hoursQuestion({ name: 'Tom', time_zone: 'America/New_York' }, NIGHT_IN_INDIA)).toBeNull();
		// 19:00 is outside; 09:00 is inside.
		expect(hoursQuestion({ name: 'Tom', time_zone: 'UTC' }, new Date('2026-12-23T19:00:00Z'))).toBe('It is 19:00 for Tom. Call anyway?');
		expect(hoursQuestion({ name: 'Tom', time_zone: 'UTC' }, new Date('2026-12-23T09:00:00Z'))).toBeNull();
		// No clock known: no question.
		expect(hoursQuestion({ name: 'Tom' }, NIGHT_IN_INDIA)).toBeNull();
	});

	it('is not asked when calling hours are switched off', () => {
		expect(hoursQuestion({ name: 'Tom', country: 'IN' }, NIGHT_IN_INDIA, false)).toBeNull();
		setCallingHours(false);
		expect(callingHours.on).toBe(false);
		expect(hoursQuestion({ name: 'Tom', country: 'IN' }, NIGHT_IN_INDIA)).toBeNull();
	});

	it('asks with Call anyway and Not now, and answers what was pressed', async () => {
		const asked = askCallingHours({ name: 'Tom', country: 'IN' }, NIGHT_IN_INDIA);
		expect(confirmState.current).toMatchObject({ title: 'It is 04:30 for Tom. Call anyway?', confirmLabel: 'Call anyway', cancelLabel: 'Not now', confirmTestid: 'call-anyway' });
		confirmState.current!.resolve(false);
		expect(await asked).toBe(false);
		await expect(askCallingHours({ name: 'Tom' }, NIGHT_IN_INDIA)).resolves.toBe(true);
	});

	it('wraps a call item: Not now calls nobody, Call anyway calls', async () => {
		vi.useFakeTimers();
		vi.setSystemTime(NIGHT_IN_INDIA);
		const run = vi.fn();
		const item = askingFirst({ label: 'Call', run }, { name: 'Tom', country: 'IN' });
		item.run();
		expect(confirmState.current).not.toBeNull();
		confirmState.current!.resolve(false);
		for (let i = 0; i < 5; i++) await Promise.resolve();
		expect(run).not.toHaveBeenCalled();
		item.run();
		confirmState.current!.resolve(true);
		await vi.waitFor(() => expect(run).toHaveBeenCalledTimes(1));
		// A greyed item is left as it is.
		const greyed = { label: 'Call', disabled: true, run };
		expect(askingFirst(greyed, { name: 'Tom', country: 'IN' })).toBe(greyed);
	});

	it("the number's menu asks before it calls", async () => {
		vi.useFakeTimers();
		vi.setSystemTime(NIGHT_IN_INDIA);
		resetPhone();
		const dial = vi.fn();
		phone.set({ calling: true, countries: ['+91'], dock: 'ready', narrow: false, dial });
		const who = { id: 'p1', name: 'Anita Rao', company_name: null, do_not_contact: false, whatsapp_opt_out: false, country: 'IN' };
		const number = { id: 'ph1', e164: '+919876501234', is_main: true, valid: true };
		const [call] = phoneMenuItems(who, number);
		call.run();
		expect(confirmState.current?.title).toBe('It is 04:30 for Anita Rao. Call anyway?');
		expect(dial).not.toHaveBeenCalled();
		confirmState.current!.resolve(true);
		await vi.waitFor(() => expect(dial).toHaveBeenCalledTimes(1));
	});
});
