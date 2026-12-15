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

export const mergeTitle = (remove: string, keep: string): string => `Merge ${remove} into ${keep}`;
export const mergeBody = (remove: string, keep: string): string =>
	`${remove}'s people, projects and sign-in people move to ${keep}. ${remove} is removed. This cannot be undone.`;

/** Sentences for what the merge can refuse with. */
export const MERGE_MESSAGES: Record<string, string> = {
	forbidden: 'You do not have the right to merge companies.',
	not_found: 'One of these companies is not there any more. Reload and try again.',
	same_company: 'Choose two different companies.'
};
