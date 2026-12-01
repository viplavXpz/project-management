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
	if (channel === 'whatsapp' && !s.whatsapp.available) {
		return { on: value, disabled: true, reason: 'WhatsApp needs a phone number on your account.' };
	}
	if (channel === 'whatsapp' && !s.whatsapp.on) {
		return { on: value, disabled: false, reason: 'WhatsApp is turned off for you above, so none are sent.' };
	}
	return { on: value, disabled: false };
}

/** The sentence about the email address (the address, or why it is not used). */
export function emailStatus(s: NotifySettings): string {
	if (!s.email.address) return 'There is no email address on your account.';
	if (s.email.suppressed) {
		const why = s.email.suppressed.reason === 'complaint' ? 'you marked a message as spam' : 'a message to it bounced';
		return `We stopped sending email to ${s.email.address} because ${why}. Ask an Admin to check the address.`;
	}
	return `Email goes to ${s.email.address}.`;
}

/** The sentence about WhatsApp (the number, or why it is not used). */
export function whatsappStatus(s: NotifySettings): string {
	if (!s.whatsapp.available) return 'There is no phone number on your account, so WhatsApp is not used.';
	if (!s.whatsapp.on) return `WhatsApp is off. Nothing is sent to ${s.whatsapp.phone ?? 'your number'}.`;
	if (s.whatsapp.unreachable) {
		return `${s.whatsapp.phone ?? 'Your number'} is not on WhatsApp, so messages go by email for now.`;
	}
	return `WhatsApp messages go to ${s.whatsapp.phone ?? 'your number'}.`;
}
