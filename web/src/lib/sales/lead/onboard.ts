/** What the onboarding dialog needs to decide, kept out of the component so it can be tested. */
import type { components } from '$lib/api/schema';

export type OnboardCheck = components['schemas']['SalesOnboardCheck'];

export interface DialogState {
	projectName: string;
	/** Chosen contact ids. */
	contacts: string[];
	/** Reuse the portal client that has the same name (when there is one). */
	useExisting: boolean;
}

/** Save needs a project name and at least one contact. */
export function canSave(s: DialogState): boolean {
	return s.projectName.trim() !== '' && s.contacts.length > 0;
}

/** The portal client with the same name, which the dialog offers to use. */
export function existingClient(check: Pick<OnboardCheck, 'existing_clients'>): { id: string; name: string } | null {
	return check.existing_clients[0] ?? null;
}

/** Wording for the existing-client choice. */
export function existingText(client: { name: string }): string {
	return `${client.name} is already a client. Use the existing client.`;
}

/** The people to tick when the dialog opens: the one person, or those at DC or MS. */
export function preselected(people: { id: string; status: string }[]): string[] {
	if (people.length === 1) return [people[0].id];
	return people.filter((p) => p.status === 'DC' || p.status === 'MS').map((p) => p.id);
}

/** The request to send. A client of the same name is reused only when the person chose to. */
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
	client_exists: 'A client with this name already exists. Choose to use the existing client.'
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
