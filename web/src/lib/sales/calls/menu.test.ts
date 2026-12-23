import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PersonRef, PhoneRef } from '../types';
import { wrapUp } from '../wrapup.svelte';
import { callItem, fromMyPhone, offlineChoice } from './menu';
import { phone, resetPhone } from './phone.svelte';

const anita: PersonRef = {
	id: 'p1',
	name: 'Anita Rao',
	company_name: 'Brightleaf',
	do_not_contact: false,
	whatsapp_opt_out: false
};
const main: PhoneRef = { id: 'ph1', e164: '+919876501234', is_main: true, valid: true };

function ready() {
	phone.set({ calling: true, countries: ['+91'], dock: 'ready', narrow: false });
}

describe('the Call entry of a phone menu', () => {
	beforeEach(() => {
		resetPhone();
		wrapUp.close();
	});

	it('ready_rep_gets_call', () => {
		ready();
		const dial = vi.fn();
		phone.set({ dial });
		const item = callItem(anita, main);
		expect(item.label).toBe('Call');
		expect(item.disabled).toBe(false);
		item.run();
		expect(dial).toHaveBeenCalledWith(anita, main);
	});

	it('offline_phone_says_so', () => {
		ready();
		phone.set({ dock: 'offline' });
		const item = callItem(anita, main);
		expect(item.label).toBe('Call');
		expect(item.disabled).toBe(true);
		expect(item.reason).toBe('Your phone is offline');
		const dial = vi.fn();
		phone.set({ dial });
		item.run();
		expect(dial).not.toHaveBeenCalled();
	});

	it('another_tab_is_the_phone_and_still_calls', () => {
		ready();
		phone.set({ dock: 'other_tab' });
		const item = callItem(anita, main);
		expect(item.label).toBe('Call');
		expect(item.disabled).toBe(false);
		expect(item.hint).toBe('Rings in your phone tab');
	});

	it('do_not_contact_is_disabled', () => {
		ready();
		const item = callItem({ ...anita, do_not_contact: true }, main);
		expect(item.disabled).toBe(true);
		expect(item.reason).toBe('Marked do not contact');
	});

	it('an_invalid_number_is_disabled', () => {
		ready();
		const item = callItem(anita, { ...main, valid: false });
		expect(item.disabled).toBe(true);
		expect(item.reason).toBe('Not a number we can call');
	});

	it('a_uae_number_is_call_from_my_phone', () => {
		ready();
		const item = callItem(anita, { ...main, e164: '+971501234567' });
		expect(item.label).toBe('Call from my phone');
		expect(item.disabled).toBe(false);
	});

	it('a_phone_width_screen_is_call_from_my_phone', () => {
		ready();
		phone.set({ narrow: true });
		expect(callItem(anita, main).label).toBe('Call from my phone');
	});

	it('call from my phone opens a wrap-up with a fresh key each press', () => {
		// The tests run in Node: the dialler's address goes to a stand-in window.
		vi.stubGlobal('window', { location: { href: '' } });
		fromMyPhone(anita, main).run();
		const first = wrapUp.pending?.key;
		wrapUp.close();
		fromMyPhone(anita, main).run();
		const second = wrapUp.pending?.key;
		vi.unstubAllGlobals();
		const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
		expect(first).toMatch(uuid);
		expect(second).toMatch(uuid);
		expect(second).not.toBe(first);
	});

	it('a_rep_without_calling_gets_call_from_my_phone', () => {
		expect(callItem(anita, main).label).toBe('Call from my phone');
	});

	it('on_a_call_or_with_a_wrap_up_waiting_no_new_call', () => {
		ready();
		phone.set({ busy: true });
		expect(callItem(anita, main).reason).toBe('You are on a call');
		phone.set({ busy: false });
		wrapUp.open({ personId: 'p2', source: 'browser' });
		const item = callItem(anita, main);
		expect(item.disabled).toBe(true);
		expect(item.reason).toBe('Wrap up the last call first');
		// The reason never leaves the rep without a way there: a link to the lead whose call waits.
		expect(item.go).toEqual({ href: '/sales/people/p2', label: 'Open that lead' });
		wrapUp.close();
		wrapUp.open({ personId: 'p2', source: 'phone', name: 'Arjun Das' });
		expect(callItem(anita, main).go).toEqual({ href: '/sales/people/p2', label: 'Open Arjun Das' });
		expect(fromMyPhone(anita, main).go).toEqual({ href: '/sales/people/p2', label: 'Open Arjun Das' });
		// Any other reason has nowhere to send them.
		wrapUp.close();
		phone.set({ busy: true });
		expect(callItem(anita, main).go).toBeUndefined();
		phone.set({ busy: false });
		wrapUp.open({ personId: 'p2', source: 'browser' });
		// "Call again" to the same person is allowed.
		wrapUp.close();
		wrapUp.open({ personId: 'p1', source: 'browser' });
		expect(callItem(anita, main).disabled).toBe(false);
	});

	it('a_call_in_the_browser_greys_call_from_my_phone', () => {
		// A browser call is on (from a wider window, or the phone tab): "Call from my phone" is not
		// offered as a live button meanwhile (shots #3).
		ready();
		phone.set({ narrow: true, busy: true });
		const item = callItem(anita, main);
		expect(item.label).toBe('Call from my phone');
		expect(item.disabled).toBe(true);
		expect(item.reason).toBe('You are on a call');
	});

	it('an_offline_phone_offers_reconnect_or_my_phone_on_the_lead_page', () => {
		ready();
		expect(offlineChoice(anita, main)).toBe(false);
		phone.set({ dock: 'offline' });
		expect(offlineChoice(anita, main)).toBe(true);
		// Nothing else stops the call: busy, do not contact, a wrap-up waiting, a phone's screen.
		expect(offlineChoice({ ...anita, do_not_contact: true }, main)).toBe(false);
		phone.set({ busy: true });
		expect(offlineChoice(anita, main)).toBe(false);
		phone.set({ busy: false, narrow: true });
		expect(offlineChoice(anita, main)).toBe(false);
	});

	it('call_from_my_phone_opens_the_dialler_and_the_outcome', () => {
		ready();
		phone.set({ dock: 'offline' });
		const dial = vi.fn();
		phone.set({ dial });
		const item = fromMyPhone(anita, main);
		expect(item.label).toBe('Call from my phone');
		const loc = { href: '' };
		vi.stubGlobal('window', { location: loc });
		item.run();
		vi.unstubAllGlobals();
		expect(loc.href).toBe('tel:+919876501234');
		expect(dial).not.toHaveBeenCalled();
		expect(wrapUp.pending).toMatchObject({ personId: 'p1', source: 'phone' });
	});
});

