/** What the one company page draws, and the words it uses. Pure, so it runs in the unit test. */
import type { components } from '$lib/api/schema';
import { instantDay } from '$lib/format';

export type CompanyView = components['schemas']['CompanyView'];
export type CompanyItem = components['schemas']['CompanyItem'];
export type CompanyPeople = components['schemas']['CompanyPeople'];
export type CompanyProject = components['schemas']['CompanyProjectView'];

export type Section = 'people' | 'sales' | 'projects' | 'sign_in';

/** The words above each section. */
export const SECTION_TITLE: Record<Section, string> = {
	people: 'People',
	sales: 'Sales',
	projects: 'Projects',
	sign_in: 'Who can sign in'
};

/**
 * The sections the page draws, in order. People and Sales are for who reads the sales part (the
 * server sends `sales` only to them); Projects is for everyone who may open the company; Who can
 * sign in is for who manages clients (`project.create`), and only for a company that is a client.
 */
export function sections(view: Pick<CompanyView, 'sales' | 'client_since'>, me: { studio_caps?: string[] }): Section[] {
	const out: Section[] = [];
	if (view.sales) out.push('people', 'sales');
	out.push('projects');
	if ((me.studio_caps ?? []).includes('project.create') && !!view.client_since) out.push('sign_in');
	return out;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Prospect", or "Client since Dec 2026" (the studio's calendar month of its first project). */
export function stageText(company: { client_since?: string | null }): string {
	if (!company.client_since) return 'Prospect';
	const [y, m] = instantDay(company.client_since).split('-').map(Number);
	return `Client since ${MONTHS[m - 1]} ${y}`;
}

/** The words for a project's state. */
export const STATE_WORDS: Record<string, string> = {
	setting_up: 'Setting up',
	in_production: 'In production',
	delivered: 'Delivered'
};
export const stateWord = (state: string): string => STATE_WORDS[state] ?? state;

/** A rep's Projects row: "{name} · {state} · delivery {date}", no date: no " · delivery …". `day` writes the date. */
export function projectLine(p: Pick<CompanyProject, 'name' | 'state' | 'delivery_on'>, day: (d: string) => string): string {
	return [p.name, stateWord(p.state), ...(p.delivery_on ? [`delivery ${day(p.delivery_on)}`] : [])].join(' · ');
}

/** A studio reader's row detail (the name is the link): "In production · delivery Tue 22 Dec". */
export function projectDetail(p: Pick<CompanyProject, 'state' | 'delivery_on'>, day: (d: string) => string): string {
	return [stateWord(p.state), ...(p.delivery_on ? [`delivery ${day(p.delivery_on)}`] : [])].join(' · ');
}

/** "Also at this company" row: "with Rina", or "with nobody yet". */
export const withRep = (repName: string | null | undefined): string => `with ${repName || 'nobody yet'}`;

/** The words for a client person's status on "Who can sign in". */
export const SIGN_IN_STATUS: Record<string, string> = {
	active: '',
	invited: 'invited',
	expired: 'invitation expired',
	withdrawn: 'withdrawn'
};
