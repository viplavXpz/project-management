import { describe, expect, it } from 'vitest';
import {
	OUTSIDE_OFF,
	channelWorks,
	emailStatus,
	firstSignInNoticeDue,
	outsideSentence,
	switchState,
	testDone,
	testIntro,
	visibleCategories,
	whatsappStatus
} from './prefs';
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
		const off = settings({ whatsapp: { available: true, on: false, informed: true, unreachable: false, opted_out_by_reply: false, phone: '+9198' } });
		expect(switchState(recorded, 'email', off)?.disabled).toBe(true);
		const wa = switchState(reviews, 'whatsapp', off);
		expect(wa?.disabled).toBe(false);
		expect(wa?.reason).toMatch(/turned off/i);
	});
	it('says a muted category that keeps one is emailed anyway once WhatsApp is off', () => {
		const muted = { ...recorded, channels: { email: false, whatsapp: true } } as CategoryRow;
		const off = settings({ whatsapp: { available: true, on: false, informed: true, unreachable: false, opted_out_by_reply: false, phone: '+9198' } });
		const sw = switchState(muted, 'email', off);
		expect(sw?.on).toBe(false);
		expect(sw?.disabled).toBe(false);
		expect(sw?.reason).toBe('Nothing else can reach you, so these still come by email.');
		// WhatsApp works: the mute holds, nothing to say.
		expect(switchState(muted, 'email', settings())).toEqual({ on: false, disabled: false });
		// An ordinary category stays muted.
		expect(switchState({ ...reviews, channels: { email: false, whatsapp: true } }, 'email', off)?.reason).toBeUndefined();
		const still = 'Decisions the studio records for you still come by email.';
		expect(whatsappStatus({ ...off, categories: [recorded] })).toContain(still);
		expect(whatsappStatus({ ...off, categories: [reviews] })).not.toContain(still);
	});
	it('disables WhatsApp without a phone and says why', () => {
		const none = settings({ whatsapp: { available: false, on: false, informed: false, unreachable: false, opted_out_by_reply: false } });
		const wa = switchState(reviews, 'whatsapp', none);
		expect(wa?.disabled).toBe(true);
		// CLIENT-12: nothing is sent without a phone, so the switch does not read as on.
		expect(wa?.on).toBe(false);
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
		expect(whatsappStatus(settings({ whatsapp: { available: false, on: false, informed: false, unreachable: false, opted_out_by_reply: false } }))).toMatch(/no phone/);
	});
});

describe('sending switched off (P-3)', () => {
	const off = settings({ email_live: false, whatsapp_live: false });
	it('says plainly that messages outside the portal are not switched on', () => {
		expect(OUTSIDE_OFF).toBe('Messages outside the portal are not switched on yet.');
		expect(outsideSentence(off)).toContain('Messages outside the portal are not switched on yet');
		expect(outsideSentence(settings())).toBeNull();
		expect(outsideSentence(settings({ whatsapp_live: false }))).toMatch(/WhatsApp is not switched on yet/);
	});
	it('shows the first sign-in notice only when WhatsApp is live', () => {
		const fresh = { available: true, on: true, informed: false, unreachable: false, opted_out_by_reply: false, phone: '+9198' };
		expect(firstSignInNoticeDue(settings({ whatsapp: fresh }))).toBe(true);
		expect(firstSignInNoticeDue(settings({ whatsapp: fresh, whatsapp_live: false }))).toBe(false);
		expect(firstSignInNoticeDue(settings({ whatsapp: { ...fresh, informed: true } }))).toBe(false);
		expect(firstSignInNoticeDue(settings({ whatsapp: { ...fresh, available: false } }))).toBe(false);
	});
	it('does not promise delivery from the test button', () => {
		expect(testIntro(off)).toMatch(/not switched on/i);
		expect(testIntro(off)).not.toMatch(/we send one short message/i);
		expect(testDone(off)).not.toMatch(/arrive/i);
		expect(testDone(off)).toMatch(/notifications/i);
		expect(testDone(settings())).toMatch(/arrive/i);
	});
});

describe('settings details (P-8, P-12)', () => {
	it('tells a person who replied STOP', () => {
		const s = settings({
			whatsapp: { available: true, on: false, informed: true, unreachable: false, phone: '+9198', opted_out_by_reply: true }
		});
		expect(whatsappStatus(s)).toMatch(/You replied STOP on WhatsApp/);
	});
	it('drops the client Progress row', () => {
		const rows = [{ ...reviews }, { ...reviews, key: 'progress' }] as CategoryRow[];
		expect(visibleCategories(rows).map((r) => r.key)).toEqual(['reviews']);
	});
});
