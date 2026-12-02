import type { CategoryRow, ChannelKey, NotifySettings } from './types';

export interface SwitchState {
	/** Whether the person has this channel on for the category. */
	on: boolean;
	/** The switch cannot be changed now. */
	disabled: boolean;
	/** Why, in words (shown beside the switch, linked by `aria-describedby`). */
	reason?: string;
}

/** Whether a channel can reach the person at all right now. */
export function channelWorks(channel: ChannelKey, s: NotifySettings): boolean {
	if (channel === 'email') return !!s.email.address && !s.email.suppressed;
	return s.whatsapp.available && s.whatsapp.on && !s.whatsapp.unreachable;
}

/**
 * What one switch of the table does. A channel the category does not offer returns `null` (no
 * switch is drawn); admin alerts offer none. WhatsApp switches stay changeable while the master
 * switch is off (the choice is kept) but say so. The last working channel of a category that
 * keeps one cannot be turned off.
 */
export function switchState(row: CategoryRow, channel: ChannelKey, s: NotifySettings): SwitchState | null {
	const value = row.channels[channel];
	if (value === undefined || value === null) return null;
	const other: ChannelKey = channel === 'email' ? 'whatsapp' : 'email';
	if (value && row.keeps_one) {
		const otherValue = row.channels[other];
		const otherKeepsIt = otherValue === true && channelWorks(other, s);
		if (!otherKeepsIt) {
			return {
				on: true,
				disabled: true,
				reason: 'At least one way of reaching you has to stay on for this.'
			};
		}
	}
	// Muted, but nothing else can reach the person: the server sends it here all the same (D5,
	// spec §9: a WhatsApp opt-out is always honoured, a recorded decision always arrives).
	if (!value && row.keeps_one && channelWorks(channel, s) && !(row.channels[other] === true && channelWorks(other, s))) {
		return {
			on: false,
			disabled: false,
			reason: `Nothing else can reach you, so these still come by ${channel === 'email' ? 'email' : 'WhatsApp'}.`
		};
	}
	if (channel === 'whatsapp' && !s.whatsapp.available) {
		return { on: false, disabled: true, reason: 'WhatsApp needs a phone number on your account.' };
	}
	if (channel === 'whatsapp' && !s.whatsapp.on) {
		return { on: value, disabled: false, reason: 'WhatsApp is turned off for you above, so none are sent.' };
	}
	return { on: value, disabled: false };
}

export const OUTSIDE_OFF = 'Messages outside the portal are not switched on yet.';

/** Notification email is switched on (a missing field reads as on). */
export const emailLive = (s: NotifySettings) => s.email_live !== false;
/** WhatsApp notifications are switched on (a missing field reads as on). */
export const whatsappLive = (s: NotifySettings) => s.whatsapp_live !== false;

/** Neither email nor WhatsApp leaves the portal yet. */
export const nothingOutside = (s: NotifySettings) => !emailLive(s) && !whatsappLive(s);

/** The sentence about sending being off (both channels, or one), or `null` when it is on. */
export function outsideSentence(s: NotifySettings): string | null {
	if (nothingOutside(s)) {
		return `${OUTSIDE_OFF} Everything still shows in your notifications here.`;
	}
	if (!emailLive(s)) return 'Email is not switched on yet. Everything still shows in your notifications here.';
	if (!whatsappLive(s)) return 'WhatsApp is not switched on yet. Everything still shows in your notifications here.';
	return null;
}

/** The first-sign-in WhatsApp notice shows only when WhatsApp can actually send. */
export function firstSignInNoticeDue(s: NotifySettings): boolean {
	return whatsappLive(s) && s.whatsapp.available && !s.whatsapp.informed;
}

/** The line above the test button: it never promises delivery while sending is off. */
export function testIntro(s: NotifySettings): string {
	if (nothingOutside(s)) {
		return 'Messages outside the portal are not switched on yet, so a test shows only in your notifications here.';
	}
	return 'We send one short message to your email and WhatsApp (if they are on) to show you what to expect.';
}

/** What the person is told after pressing the test button. */
export function testDone(s: NotifySettings): string {
	if (nothingOutside(s)) {
		return 'Test message added to your notifications. Nothing was sent by email or WhatsApp because sending is not switched on yet.';
	}
	return 'Test message sent. It should arrive in a moment.';
}

/** The rows the settings page draws: the client "Progress" row is gone (no such message any more). */
export function visibleCategories(rows: CategoryRow[]): CategoryRow[] {
	return rows.filter((r) => (r.key as string) !== 'progress');
}

/** The sentence about the email address (the address, or why it is not used). */
export function emailStatus(s: NotifySettings): string {
	if (!s.email.address) return 'There is no email address on your account.';
	if (s.email.suppressed) {
		const why = s.email.suppressed.reason === 'complaint' ? 'you marked a message as spam' : 'a message to it bounced';
		return `We stopped sending email to ${s.email.address} because ${why}. Ask an Admin to check the address.`;
	}
	if (!emailLive(s)) return `Email would go to ${s.email.address}, but it is not switched on yet.`;
	return `Email goes to ${s.email.address}.`;
}

/** The sentence about WhatsApp (the number, or why it is not used). */
export function whatsappStatus(s: NotifySettings): string {
	if (!s.whatsapp.available) return 'There is no phone number on your account, so WhatsApp is not used.';
	if (s.whatsapp.opted_out_by_reply) {
		return `You replied STOP on WhatsApp, so nothing is sent to ${s.whatsapp.phone ?? 'your number'}. Turn WhatsApp on here to get messages again.`;
	}
	if (!s.whatsapp.on) {
		const still = s.categories.some((r) => r.keeps_one) && channelWorks('email', s);
		return `WhatsApp is off. Nothing is sent to ${s.whatsapp.phone ?? 'your number'}.${still ? ' Decisions the studio records for you still come by email.' : ''}`;
	}
	if (s.whatsapp.unreachable) {
		return `${s.whatsapp.phone ?? 'Your number'} is not on WhatsApp, so messages go by email for now.`;
	}
	if (!whatsappLive(s)) return `WhatsApp would go to ${s.whatsapp.phone ?? 'your number'}, but it is not switched on yet.`;
	return `WhatsApp messages go to ${s.whatsapp.phone ?? 'your number'}.`;
}
