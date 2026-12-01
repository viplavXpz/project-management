import type { CategoryKey } from './types';

/** What each category is called and what it covers, in the words the settings page uses. Keyed
 *  by the API's category key; `labels.test.ts` fails when the API adds one without a label. */
export const CATEGORIES: Record<CategoryKey, { label: string; description: string; side: 'client' | 'studio' }> = {
	reviews: { label: 'Reviews', description: 'A new version is ready for you to look at.', side: 'client' },
	plans_dates: {
		label: 'Plans and dates',
		description: 'A plan or a date change is waiting for your answer.',
		side: 'client'
	},
	rounds: {
		label: 'Review rounds',
		description: 'Answers about extra review rounds, and rounds that were not counted.',
		side: 'client'
	},
	delivery: { label: 'Final files', description: 'Your final files are ready, or were taken back.', side: 'client' },
	recorded_for_you: {
		label: 'Decisions recorded for you',
		description: 'The studio wrote down a decision on your behalf.',
		side: 'client'
	},
	studio_notes: { label: 'Notes from the studio', description: 'A note from your project contact.', side: 'client' },
	reminders: { label: 'Reminders', description: 'A nudge when something is still waiting for you.', side: 'client' },
	progress: { label: 'Progress', description: 'A stage of your project is finished.', side: 'client' },
	feedback: { label: 'Client feedback', description: 'A client sent feedback on a version.', side: 'studio' },
	client_answers: {
		label: 'Client answers',
		description: 'A client approved, answered a plan or a date change, or asked for an extra round.',
		side: 'studio'
	},
	my_work: { label: 'My work', description: 'Work is given to you, or its dates changed.', side: 'studio' },
	team_recorded: {
		label: 'Decisions recorded by colleagues',
		description: 'A colleague wrote down a decision for a client.',
		side: 'studio'
	},
	client_delays: {
		label: 'Late clients',
		description: 'Something has waited for a client past its due day.',
		side: 'studio'
	},
	clashes: { label: 'Double-booking', description: 'Someone is booked twice on the same days.', side: 'studio' },
	digest: { label: 'Daily summary', description: 'One email at 9 am IST with what needs attention.', side: 'studio' },
	admin_alerts: {
		label: 'System alerts',
		description: 'Problems with the portal. These are always sent and cannot be turned off.',
		side: 'studio'
	}
};

export const CATEGORY_KEYS = Object.keys(CATEGORIES) as CategoryKey[];

export function categoryLabel(key: string | undefined | null): string {
	if (!key) return 'Test message';
	return (CATEGORIES as Record<string, { label: string }>)[key]?.label ?? key;
}

/** The category keys a person of `side` can filter their notices by. */
export function categoriesFor(side: 'client' | 'studio'): CategoryKey[] {
	return CATEGORY_KEYS.filter((k) => CATEGORIES[k].side === side);
}

export const CHANNEL_LABEL = { email: 'Email', whatsapp: 'WhatsApp' } as const;

/** "Email for Reviews": the accessible name of a switch. */
export function switchLabel(channel: 'email' | 'whatsapp', category: CategoryKey): string {
	return `${CHANNEL_LABEL[channel]} for ${CATEGORIES[category].label}`;
}

/** The bell's accessible name: "Notifications, 3 unread". */
export function bellLabel(unread: number): string {
	return unread > 0 ? `Notifications, ${unread} unread` : 'Notifications';
}

/** The number on the bell: "99+" above 99. */
export function bellCount(unread: number): string {
	return unread > 99 ? '99+' : String(unread);
}

/** How long ago, in plain words ("just now", "5 min ago", "3 h ago", "2 Dec"). */
export function ago(iso: string, now: Date, zone?: string): string {
	const then = new Date(iso);
	const mins = Math.floor((now.getTime() - then.getTime()) / 60_000);
	if (mins < 1) return 'just now';
	if (mins < 60) return `${mins} min ago`;
	const hours = Math.floor(mins / 60);
	if (hours < 24) return `${hours} h ago`;
	return then.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', timeZone: zone });
}
