import type { StudioProjectPerson } from '$lib/project/types';

/**
 * Whether the reader may take `person` off the project (the server's rule). A role reaching every
 * project is never on it by assignment, so never. Taking the creator or the contact off takes over who
 * leads it, so only someone who leads it (the project's `version.share`) or manages people
 * (`users.manage`) may (audit round 3, 3.3). `caps`: the reader's project and studio capabilities.
 */
export function removable(person: Pick<StudioProjectPerson, 'reaches_all' | 'creator' | 'contact'>, caps: ReadonlySet<string>): boolean {
	if (person.reaches_all) return false;
	return caps.has('version.share') || caps.has('users.manage') || !(person.creator || person.contact);
}
