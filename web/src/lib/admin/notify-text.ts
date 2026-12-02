/** Plain sentences for the admin notification page (Plan 7, S3). */
import type { components } from '$lib/api/schema';

type Email = components['schemas']['EmailStatusView'];
type WhatsApp = components['schemas']['WhatsAppStatusView'];
type Person = components['schemas']['UnreachablePersonView'];

/** 0.006 is "0.6%", 0.05 is "5%", 0.0025 is "0.25%": no more digits than needed. */
export function percent(rate: number): string {
	return `${Number((rate * 100).toFixed(2))}%`;
}

/** "2 of 340 emails bounced in 30 days (0.6%)." */
export function bounceSentence(e: Email): string {
	if (e.sends_30d === 0) return 'No notification emails sent in the last 30 days.';
	const noun = e.sends_30d === 1 ? 'email' : 'emails';
	return `${e.bounces_30d} of ${e.sends_30d} ${noun} bounced in 30 days (${percent(e.bounce_rate)}).`;
}

/** "1 person complained about the 340 emails sent in 30 days (0.29%)." Empty when nothing was sent. */
export function complaintSentence(e: Email): string {
	if (e.sends_30d === 0) return '';
	const who = e.complaints_30d === 1 ? '1 person' : `${e.complaints_30d} people`;
	return `${who} complained about the ${e.sends_30d} emails sent in 30 days (${percent(e.complaint_rate)}).`;
}

/** When email pauses by itself, and why that protects sign-in codes. */
export function limitSentence(e: Email): string {
	return `Email pauses by itself at ${percent(e.bounce_limit)} bounced or ${percent(e.complaint_limit)} complaints, once at least ${e.min_sends} have been sent. That is half of what Amazon allows, so sign-in codes keep working.`;
}

/** "12 of 250 people messaged on WhatsApp in the last 24 hours." */
export function whatsappSentence(w: WhatsApp): string {
	return `${w.unique_24h} of ${w.limit} people messaged on WhatsApp in the last 24 hours. New people get email instead once ${Math.floor(w.limit * 0.9)} is reached.`;
}

/** How many of the WhatsApp message templates are listed as approved by Meta. */
export function templatesSentence(w: WhatsApp): string {
	if (w.templates_approved >= w.templates_total) {
		return `All ${w.templates_total} WhatsApp message templates are listed as approved.`;
	}
	return `${w.templates_approved} of ${w.templates_total} WhatsApp message templates are listed as approved. The others cannot be sent yet.`;
}

/** Held and queued counts of the send queue (the API sends them when it can). */
export interface Queue {
	held: number;
	queued: number;
}

/** "1 message is queued to send and 2 are held (quiet hours or paused email)." */
export function queueSentence(q: Queue | undefined | null): string {
	if (!q) return '';
	if (q.held === 0 && q.queued === 0) return 'Nothing is waiting to be sent.';
	const held = q.held === 1 ? '1 message is held' : `${q.held} messages are held`;
	const heldWhy = ' (quiet hours or paused email).';
	if (q.queued === 0) return `${held}${heldWhy}`;
	if (q.held === 0) return q.queued === 1 ? '1 message is queued to send.' : `${q.queued} messages are queued to send.`;
	const queued = q.queued === 1 ? '1 message is queued to send' : `${q.queued} messages are queued to send`;
	const heldShort = q.held === 1 ? '1 is held' : `${q.held} are held`;
	return `${queued} and ${heldShort}${heldWhy}`;
}

const EVENTS: Record<string, string> = {
	review_ready: 'A version is ready for review',
	feedback_arrived: 'Feedback arrived',
	plan_sent: 'The plan was sent',
	date_change_requested: 'A date change was requested',
	assigned_to_you: 'Work was assigned',
	access_ending: 'Access to the portal ends soon',
	admin_alert: 'System alert',
	whatsapp_reply: 'A WhatsApp reply',
	test: 'Test message'
};

/** An event key as words ("client_late" reads as "Client late"). */
export function eventLabel(key: string): string {
	if (EVENTS[key]) return EVENTS[key];
	const words = key.replace(/_/g, ' ');
	return words.charAt(0).toUpperCase() + words.slice(1);
}

export function channelLabel(channel: string): string {
	return channel === 'whatsapp' ? 'WhatsApp' : channel === 'email' ? 'Email' : channel;
}

/** Why a person cannot be reached, in words. */
export function unreachableReasons(p: Person): string[] {
	const out: string[] = [];
	if (p.email_suppressed) {
		const addr = p.email_suppressed.address ? ` to ${p.email_suppressed.address}` : '';
		out.push(
			p.email_suppressed.reason === 'complaint'
				? `Marked our email as spam${addr}. Email is stopped.`
				: `Emails${addr} bounced. Email is stopped until the address is fixed.`
		);
	}
	if (p.whatsapp_opted_out) out.push('Turned WhatsApp off (or replied STOP).');
	if (p.whatsapp_unreachable) out.push('WhatsApp cannot deliver to this number.');
	return out;
}
