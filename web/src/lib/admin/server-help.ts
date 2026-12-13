/**
 * What Health and Setup say about a fault only the person who runs the server can fix (ruling 12):
 * what stops working, how serious (three plain levels), who can fix it, and the message to hand
 * on ("Copy for the person who runs the server"). Pure, so it is unit-tested. The page itself never
 * shows a setting's name (WHATSAPP_PROVIDER); only the copied message may.
 */

/** How serious: act now, soon, or only for information. */
export type Level = 'now' | 'soon' | 'fyi';

export const LEVEL_WORD: Record<Level, string> = {
	now: 'Act now',
	soon: 'Soon',
	fyi: 'For information'
};

/** The order of the groups on a page: the most serious first. */
export const LEVEL_ORDER: readonly Level[] = ['now', 'soon', 'fyi'];

/** What each level means, in one line (the legend under a list of problems). */
export const LEVEL_MEANING: Record<Level, string> = {
	now: 'Something that matters has stopped, or may stop.',
	soon: 'Everything works for now, but something is not as it should be.',
	fyi: 'Nothing is wrong. It was never set up, or it is only worth knowing.'
};

/** Who fixes it. */
export const WHO = {
	you: 'You',
	server: 'Whoever runs your server',
	owner: 'The owner'
} as const;
export type Who = keyof typeof WHO;

/** The setting names a sentence of the API's carries after "Set on the server:" / "Missing on the
 *  server:" (upper-case words with an underscore); nothing else is ever taken from it. */
export function settingNames(detail: string): string[] {
	const found = detail.match(/\b[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\b/g) ?? [];
	return [...new Set(found)];
}

/** Removes the raw names, and the sentence that introduces them, from a sentence the page shows. */
export function withoutNames(detail: string): string {
	return detail
		.replace(/\s*(?:Set on the server|Missing on the server):[^.]*$/i, '')
		.replace(/\s+/g, ' ')
		.trim();
}

/**
 * The message to copy for the person who runs the server: plain first, with the technical names
 * at the end. `what` is what is wrong in a sentence, `ask` what to do about it.
 */
export function messageFor(args: { what: string; ask: string; names?: string[]; from?: string }): string {
	const lines = ['Hello. A change is needed on the Xperienz server.', '', args.what.trim(), '', `What to do: ${args.ask.trim()}`];
	if (args.names && args.names.length > 0) lines.push('', `Settings concerned: ${args.names.join(', ')}`);
	if (args.from) lines.push('', `From ${args.from}`);
	return lines.join('\n');
}

/** "1 day ago (12 Dec, 13:12)": how long ago, then when. `now` is a parameter so it can be tested. */
export function ago(then: Date, now: Date = new Date()): string {
	const minutes = Math.max(0, Math.round((now.getTime() - then.getTime()) / 60000));
	if (minutes < 2) return 'just now';
	if (minutes < 60) return `${minutes} minutes ago`;
	const hours = Math.round(minutes / 60);
	if (hours < 24) return `${hours} ${hours === 1 ? 'hour' : 'hours'} ago`;
	const days = Math.round(hours / 24);
	return `${days} ${days === 1 ? 'day' : 'days'} ago`;
}
