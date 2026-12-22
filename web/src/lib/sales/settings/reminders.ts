/** The Meeting reminders settings form: what the sales manager types, what the server takes, and
 *  what is wrong before it is sent (the server checks again). Pure. */
import type { components } from '$lib/api/schema';

export type Reminder = components['schemas']['Reminder'];

export type Unit = 'days' | 'hours' | 'minutes';

export interface ReminderRow {
	id: string;
	unit: Unit;
	amount: number | null;
	/** `HH:MM`, used by `days` only. */
	time: string;
	whatsapp: boolean;
	email: boolean;
	template: string;
	on: boolean;
}

export const MAX_REMINDERS = 10;

export const UNITS: { value: Unit; label: string }[] = [
	{ value: 'days', label: 'days before' },
	{ value: 'hours', label: 'hours before' },
	{ value: 'minutes', label: 'minutes before' }
];

export function toRow(r: Reminder): ReminderRow {
	const base = { id: r.id, whatsapp: r.whatsapp, email: r.email, template: r.email_template_id ?? '', on: r.on };
	if (r.when.unit === 'days') return { ...base, unit: 'days', amount: r.when.days, time: r.when.time };
	const m = r.when.minutes;
	return m % 60 === 0 ? { ...base, unit: 'hours', amount: m / 60, time: '09:00' } : { ...base, unit: 'minutes', amount: m, time: '09:00' };
}

export function fromRow(row: ReminderRow): Reminder {
	const amount = Number(row.amount);
	return {
		id: row.id,
		when: row.unit === 'days' ? { unit: 'days', days: amount, time: row.time } : { unit: 'minutes', minutes: row.unit === 'hours' ? amount * 60 : amount },
		whatsapp: row.whatsapp,
		email: row.email,
		email_template_id: row.template || null,
		on: row.on
	};
}

/** What is wrong with a reminder, in plain words, or null. */
export function rowProblem(row: ReminderRow): string | null {
	const n = row.amount;
	if (n === null || !Number.isInteger(Number(n)) || String(n) === '') return 'Type a whole number.';
	const amount = Number(n);
	if (row.unit === 'days' && (amount < 0 || amount > 30)) return 'Use 0 to 30 days. 0 is the day of the meeting.';
	if (row.unit === 'hours' && (amount < 1 || amount > 48)) return 'Use 1 to 48 hours.';
	if (row.unit === 'minutes' && (amount < 5 || amount > 2880)) return 'Use 5 to 2880 minutes.';
	if (row.unit === 'days' && !/^([01]\d|2[0-3]):[0-5]\d$/.test(row.time)) return 'Pick a time.';
	if (!row.whatsapp && !row.email) return 'Choose WhatsApp, email or both, or remove this reminder.';
	return null;
}

/** A reminder that has not been used before, with an id of its own. */
export function newRow(template: string, random: () => number = Math.random): ReminderRow {
	const id = `r-${Math.floor(random() * 36 ** 8).toString(36)}`;
	return { id, unit: 'days', amount: 1, time: '10:00', whatsapp: true, email: true, template, on: true };
}

/** The line about the two WhatsApp templates. */
export function whatsappLine(state: string): string {
	if (state === 'ready') return '';
	if (state === 'missing') return 'A WhatsApp reminder template is missing from Settings, WhatsApp. WhatsApp reminders are not sent without it; email still goes.';
	return 'WhatsApp reminders wait until Meta approves the two templates. Once approved, switch them on in Settings, WhatsApp. Email reminders go already.';
}
