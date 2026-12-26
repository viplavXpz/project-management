import type { StudioProjectPerson } from '$lib/project/types';

type Row = Pick<StudioProjectPerson, 'reaches_all' | 'creator' | 'contact'>;

/**
 * Whether the reader may take studio people off the project: the server's rule (owner, B16, 26 Dec
 * 2026; `db::project_people::caller_leads`). Only the project's Lead may: a role reaching every
 * project, the project's creator or its contact, or whoever manages people (`users.manage`). An
 * artist on a colleague's project, who may assign its tasks, may not (the server answers 404).
 * - `mine`: the reader's own row of the project's studio people, if they are on it;
 * - `projectCaps`: the reader's capabilities on this project (`projectCaps`), where the Lead's
 *   `version.share` is held only by its Lead (D1, B16; a role reaching every project holds it);
 * - `studioCaps`: the reader's role's own capabilities, for `users.manage`. Never `version.share`
 *   from here: a role holds it on the projects it leads only.
 */
export function leadsProject(mine: Row | undefined, projectCaps: ReadonlySet<string>, studioCaps: ReadonlySet<string>): boolean {
	return !!mine?.reaches_all || !!mine?.creator || !!mine?.contact || projectCaps.has('version.share') || studioCaps.has('users.manage');
}

/**
 * Whether "Remove from project" is offered for `person`: to the project's Lead (`leadsProject`), for
 * anyone but a role reaching every project, which is never on it by assignment.
 */
export function removable(person: Row, leads: boolean): boolean {
	return !person.reaches_all && leads;
}
