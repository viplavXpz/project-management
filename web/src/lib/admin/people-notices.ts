/**
 * What the Admin → People screen says about client people who are the last ones able to confirm
 * a plan or decide a date change (Plan 3B D8): said before the change (in the confirm dialog) and
 * after it (from the API's notices). Information only, never a refusal.
 */

/** What a change of a client person can report. */
export interface PeopleNotice {
	code: string;
	/** The projects left with nobody at the client who can confirm or decide. */
	projects?: string[];
}

type ProjectRef = string | { name: string };

/** Names joined as "A", "A and B" or "A, B and C". */
export function listNames(names: string[]): string {
	return names.length <= 1 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
}

/** The projects a person is the last decider on, as the API's pre-check names them. */
export function stuckProjects(user: { projects_left_without_decider?: ProjectRef[] | null }): string[] {
	return (user.projects_left_without_decider ?? []).map((p) => (typeof p === 'string' ? p : p.name));
}

/** Said in the confirm dialog: undefined when nothing is left without a decider. */
export function beforeSentence(user: {
	display_name: string;
	projects_left_without_decider?: ProjectRef[] | null;
}): string | undefined {
	const names = stuckProjects(user);
	return names.length
		? `${user.display_name} is the last person who can confirm or decide for ${listNames(names)}. Nobody at the client will be able to do that in the portal there, so the studio records their decisions instead.`
		: undefined;
}

/** Said once the change is made, from the response's notices ('' when there are none). */
export function afterSentence(notices: PeopleNotice[] | null | undefined): string {
	const names = (notices ?? []).filter((n) => n.code === 'no_client_confirmer').flatMap((n) => n.projects ?? []);
	return names.length
		? `Nobody at the client can confirm or decide in the portal now on ${listNames([...new Set(names)])}. Record their decisions in each project.`
		: '';
}
