import { describe, expect, it } from 'vitest';
import { channelWorks, emailStatus, switchState, whatsappStatus } from './prefs';
import type { CategoryRow, NotifySettings } from './types';

function settings(over: Partial<NotifySettings> = {}): NotifySettings {
	return {
		categories: [],
		whatsapp: { available: true, on: true, informed: true, unreachable: false, phone: '+919800000001' },
		email: { address: 'riya@kestrel.com' },
		time_zone: { tz: 'Asia/Kolkata', source: 'default' },
		quiet_hours: '21:00-09:00',
		reachable: true,
		...over
	} as NotifySettings;
}
const reviews = { key: 'reviews', side: 'client', channels: { email: true, whatsapp: true }, keeps_one: false, always_on: false } as CategoryRow;
const recorded = { ...reviews, key: 'recorded_for_you', keeps_one: true } as CategoryRow;
const alerts = { ...reviews, key: 'admin_alerts', channels: {}, always_on: true } as CategoryRow;
const digest = { ...reviews, key: 'digest', channels: { email: true } } as CategoryRow;

describe('switchState', () => {
	it('draws no switch for a channel the category does not offer', () => {
		expect(switchState(alerts, 'email', settings())).toBeNull();
		expect(switchState(alerts, 'whatsapp', settings())).toBeNull();
		expect(switchState(digest, 'whatsapp', settings())).toBeNull();
	});
	it('leaves an ordinary switch free', () => {
		expect(switchState(reviews, 'email', settings())).toEqual({ on: true, disabled: false });
	});
	it('keeps the last working channel on for a category that keeps one', () => {
		const s = switchState({ ...recorded, channels: { email: true, whatsapp: false } }, 'email', settings());
		expect(s?.disabled).toBe(true);
		expect(s?.reason).toMatch(/at least one/i);
		// The other one is on and works: both are free.
		expect(switchState(recorded, 'email', settings())?.disabled).toBe(false);
		expect(switchState(recorded, 'whatsapp', settings())?.disabled).toBe(false);
	});
	it('counts WhatsApp as lost when the master switch is off', () => {
		const off = settings({ whatsapp: { available: true, on: false, informed: true, unreachable: false, phone: '+9198' } });
		expect(switchState(recorded, 'email', off)?.disabled).toBe(true);
		const wa = switchState(reviews, 'whatsapp', off);
		expect(wa?.disabled).toBe(false);
		expect(wa?.reason).toMatch(/turned off/i);
	});
	it('disables WhatsApp without a phone and says why', () => {
		const none = settings({ whatsapp: { available: false, on: false, informed: false, unreachable: false } });
		const wa = switchState(reviews, 'whatsapp', none);
		expect(wa?.disabled).toBe(true);
		expect(wa?.reason).toMatch(/phone number/i);
	});
});

describe('statuses', () => {
	it('reports whether a channel works', () => {
		expect(channelWorks('email', settings())).toBe(true);
		expect(channelWorks('email', settings({ email: { address: 'a@b.c', suppressed: { reason: 'bounce', at: 'x' } } }))).toBe(false);
		expect(channelWorks('whatsapp', settings())).toBe(true);
	});
	it('words the address status', () => {
		expect(emailStatus(settings())).toBe('Email goes to riya@kestrel.com.');
		expect(emailStatus(settings({ email: { address: 'a@b.c', suppressed: { reason: 'complaint', at: 'x' } } }))).toMatch(/spam/);
		expect(emailStatus(settings({ email: {} }))).toMatch(/no email address/);
	});
	it('words the WhatsApp status', () => {
		expect(whatsappStatus(settings())).toBe('WhatsApp messages go to +919800000001.');
		expect(whatsappStatus(settings({ whatsapp: { available: false, on: false, informed: false, unreachable: false } }))).toMatch(/no phone/);
	});
});
