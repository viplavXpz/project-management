/** What the onboarding dialog needs to decide, kept out of the component so it can be tested. */
import type { components } from '$lib/api/schema';

export type OnboardCheck = components['schemas']['SalesOnboardCheck'];

export interface DialogState {
	projectName: string;
	/** Chosen contact ids. */
	contacts: string[];
	/**
	 * When another client has the same name: `true` ("This is the same company": the prospect is
	 * merged into that client), `false` ("It is a different company": nothing is sent, the server
	 * asks to rename this company first), `null` while nobody has chosen.
	 */
	useExisting: boolean | null;
}

/** Save needs a project name, at least one contact and, when a client has the same name, a choice about it. */
export function canSave(s: DialogState, needsChoice = false): boolean {
	return s.projectName.trim() !== '' && s.contacts.length > 0 && (!needsChoice || s.useExisting !== null);
}

/** What is still missing, said when "Mark onboarded" is pressed too soon (ui-components.md: press
 *  and say what is missing; UI audit 23 Dec, no. 76); null when it can be saved. */
export function missing(s: DialogState, needsChoice = false): string | null {
	if (s.projectName.trim() === '') return 'Name the project first.';
	if (s.contacts.length === 0) return 'Tick at least one client contact.';
	if (needsChoice && s.useExisting === null) return 'Say whether it is the same company.';
	return null;
}

/** Another client with the same name, which the dialog asks about. */
export function existingClient(check: Pick<OnboardCheck, 'existing_clients'>): { id: string; name: string } | null {
	return check.existing_clients[0] ?? null;
}

/** The question about a client of the same name, and its two answers. */
export function existingText(client: { name: string }): string {
	return `A client called ${client.name} already exists.`;
}
export const SAME_COMPANY = 'This is the same company';
export const DIFFERENT_COMPANY = 'It is a different company';

/** Where to go once it worked: the company page, of the client it now is (the same address, or the client it was merged into). */
export const afterOnboard = (clientCompanyId: string): string => `/companies/${encodeURIComponent(clientCompanyId)}`;

/** The people to tick when the dialog opens: the one person, or those at DC or MS. */
export function preselected(people: { id: string; status: string }[]): string[] {
	if (people.length === 1) return [people[0].id];
	return people.filter((p) => p.status === 'DC' || p.status === 'MS').map((p) => p.id);
}

/** The request to send. The client of the same name is merged into only when the person said it is the same company. */
export function requestBody(
	companyId: string,
	s: DialogState,
	check: Pick<OnboardCheck, 'existing_clients'>
): { company_id: string; project_name: string; contact_person_ids: string[]; use_client_company_id?: string } {
	const existing = existingClient(check);
	return {
		company_id: companyId,
		project_name: s.projectName.trim(),
		contact_person_ids: s.contacts,
		...(s.useExisting && existing ? { use_client_company_id: existing.id } : {})
	};
}

/** Whether the button is shown plainly: someone at the company is at DC or MS. */
export function readyToOnboard(people: { status: string }[]): boolean {
	return people.some((p) => p.status === 'DC' || p.status === 'MS');
}

/** Sentences for the API's refusals on this screen. */
export const ONBOARD_MESSAGES: Record<string, string> = {
	invalid_project_name: 'Enter a project name of up to 120 characters, on one line.',
	contact_needed: 'Choose at least one client contact.',
	contact_not_at_company: 'One of those people does not work at this company any more. Reload and try again.',
	unknown_company: "That client doesn't exist any more. Reload and try again.",
	already_onboarded: 'This company was already onboarded.',
	client_exists: 'Rename this company first, then onboard it.'
};

/** The status "Company onboarded": reached only by onboarding the company, which makes the
 *  client, the project and the notice (design §11; review P4). */
export const ONBOARD_CODE = 'CO';

/** What choosing a status does: Company onboarded opens onboarding for the person's company
 *  (or says to add one); anything else sets the status. */
export function statusChoice(code: string, companyId: string | null | undefined): 'status' | 'onboard' | 'no_company' {
	if (code !== ONBOARD_CODE) return 'status';
	return companyId ? 'onboard' : 'no_company';
}

/** "Close as…" on Parked: Company onboarded onboards one lead's company at a time. */
export function parkedCloseChoice(code: string, picked: number): 'close' | 'onboard' | 'one_at_a_time' {
	if (code !== ONBOARD_CODE) return 'close';
	return picked === 1 ? 'onboard' : 'one_at_a_time';
}

export const ONBOARD_TEXT = {
	no_company: 'Add a company first. Company onboarded is set by onboarding the company.',
	one_at_a_time: 'Onboard one company at a time: select one lead.'
};
