/** Merging two companies of the same name: which one stays, and the words of the dialog. */
import type { CompanyItem } from './company';

/**
 * The company to keep: the client when exactly one of the two is a client, else the first given
 * (the server lists the client first, then the oldest).
 */
export function keepOf<T extends Pick<CompanyItem, 'client_since'>>(a: T, b: T): T {
	const aClient = !!a.client_since;
	const bClient = !!b.client_since;
	return bClient && !aClient ? b : a;
}

/** Said plainly in the merge confirm: it cannot be undone (the server has no way back). */
export const MERGE_UNDO = "This can't be undone.";

export const mergeTitle = (remove: string, keep: string): string => `Merge ${remove} into ${keep}`;
export const mergeBody = (remove: string, keep: string): string =>
	`${remove}'s people, projects and sign-in people move to ${keep}. ${remove} is removed. ${MERGE_UNDO}`;

/** Sentences for what the merge can refuse with. */
export const MERGE_MESSAGES: Record<string, string> = {
	forbidden: 'You do not have the right to merge companies.',
	not_found: 'One of these companies is not there any more. Reload and try again.',
	same_company: 'Choose two different companies.'
};

/** What a company holds, as the merge confirm counts it; a number is missing when it could not be read. */
export type MergeCounts = { people?: number; projects?: number };

const plural = (n: number, one: string, many: string): string => `${n} ${n === 1 ? one : many}`;

/** "3 people, 1 project" (what could be counted); "Nothing to count" when neither number is known. */
export function countsLine(c: MergeCounts | undefined): string {
	const bits = [
		...(c?.people === undefined ? [] : [plural(c.people, 'person', 'people')]),
		...(c?.projects === undefined ? [] : [plural(c.projects, 'project', 'projects')])
	];
	return bits.length > 0 ? bits.join(', ') : 'No counts available';
}

/** The cleaned name the server compares for "looks like": lower case, no punctuation, no trailing Ltd/Pvt/Inc... */
export function cleanName(name: string): string {
	const base = name
		.toLowerCase()
		.replace(/[^\p{L}\p{N}\s]/gu, '')
		.replace(/\s+/g, ' ')
		.trim();
	return base.replace(/( (pvt|private|ltd|limited|inc|llc|llp|co|corp|gmbh))+$/, '');
}

/** Companies that look like `company`: the same cleaned name first, then those whose cleaned names start or contain one another. */
export function likelyMatches<T extends { id: string; name: string }>(company: { id: string; name: string }, others: T[]): T[] {
	const mine = cleanName(company.name);
	if (!mine) return [];
	const rank = (o: T): number => {
		const n = cleanName(o.name);
		if (n === mine) return 0;
		if (n && (n.includes(mine) || mine.includes(n))) return 1;
		return 2;
	};
	return others
		.filter((o) => o.id !== company.id && rank(o) < 2)
		.sort((a, b) => rank(a) - rank(b));
}
