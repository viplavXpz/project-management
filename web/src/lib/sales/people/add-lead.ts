/**
 * Add lead (refreshed 17 Dec 2026): who sees which field, the body of `POST /api/sales/people`,
 * and the words of Apollo's cost. Pure, so it runs in the unit tests.
 */
import type { Option } from '$lib/ui/types';
import { repWithMarket, type MarketRep } from '../market';
import type { NextAction } from './next-action';

/** The Rep choice that leaves the lead in the unassigned pool (the default). */
export const REP_POOL = 'pool';

/** The source a lead added by hand gets when none is typed. */
export const ADDED_BY_HAND = 'Added by hand';

/** The most numbers a lead can have (the server's `MAX_PHONES`). */
export const MAX_NUMBERS = 10;

/** What a caller may do on Add lead. */
export interface AddLeadPowers {
	/** Rep and List: the sales lead and Admins (`sales.assign` with `sales.see_all`). */
	assign: boolean;
	/** "Find their number and email with Apollo": those who may spend credits (`sales.import`). */
	apollo: boolean;
}

export function addLeadPowers(me: { sales_caps?: string[] } | null | undefined): AddLeadPowers {
	const caps = me?.sales_caps ?? [];
	return {
		assign: caps.includes('sales.assign') && caps.includes('sales.see_all'),
		apollo: caps.includes('sales.import')
	};
}

/** The Rep select: "Nobody yet" first (the default), then the reps as Move to… lists them. */
export function repOptions(reps: MarketRep[]): Option[] {
	// Each SDR with their market ("Rina Rep · International"): a lead of the other market asks first.
	return [{ value: REP_POOL, label: 'Nobody yet: shared out with the fresh leads' }, ...reps.map((r) => ({ value: r.user_id, label: repWithMarket(r) }))];
}

export interface ApolloRates {
	set_up: boolean;
	rates: { email: number; phone: number };
	phones_reachable: boolean;
}

/** What Apollo would look for: the email when none is typed, the number when none is typed (and
 *  Apollo can send numbers back to this copy). */
export function apolloWants(r: ApolloRates | null, typed: { email: string; phones: string[] }): { email: boolean; phone: boolean } {
	if (!r?.set_up) return { email: false, phone: false };
	return {
		email: typed.email.trim() === '',
		phone: r.phones_reachable && typed.phones.every((p) => p.trim() === '')
	};
}

const credits = (n: number, what: string) => `${n} ${what} ${n === 1 ? 'credit' : 'credits'}`;

/** "Up to 1 email credit and 8 phone credits (Apollo charges only for what it finds). Runs after
 *  Add." The Find button's own words, for one lead. Empty when there is nothing to find. */
export function apolloCostLine(r: ApolloRates | null, wants: { email: boolean; phone: boolean }): string {
	if (!r || (!wants.email && !wants.phone)) return '';
	const parts = [wants.email ? credits(r.rates.email, 'email') : '', wants.phone ? credits(r.rates.phone, 'phone') : ''].filter(Boolean);
	return `Up to ${parts.join(' and ')} (Apollo charges only for what it finds). Runs after Add.`;
}

/** "Find their number and email with Apollo", or the part still missing. */
export function apolloLabel(wants: { email: boolean; phone: boolean }): string {
	if (wants.email && wants.phone) return 'Find their number and email with Apollo';
	if (wants.phone) return 'Find their number with Apollo';
	return 'Find their email with Apollo';
}

/** Everything typed into Add lead. */
export interface LeadForm {
	name: string;
	/** Fixed by the page (a company page, a lead page). */
	companyId?: string;
	/** Picked from the matches. */
	picked?: { id: string; name: string } | null;
	/** Typed, for a new company. */
	company: string;
	website: string;
	companyLocation: string;
	/** Ask about a near company name first (false once "Keep as a new company" was chosen). */
	checkCompany: boolean;
	jobTitle: string;
	phones: string[];
	/** False once "Add anyway" was shown for a doubtful number. */
	checkPhones: boolean;
	email: string;
	linkedin: string;
	location: string;
	source: string;
	note: string;
	next: { on: string; time: string; action: NextAction; waitingFor: string };
	/** `REP_POOL` or a rep's id; only sent by those who may assign. */
	rep: string;
	/** A list's id, or ''. */
	list: string;
}

/** The body of `POST /api/sales/people`: only what was given; the rep and list only for those
 *  who may assign. */
export function leadBody(f: LeadForm, powers: AddLeadPowers): Record<string, unknown> {
	const t = (s: string) => s.trim();
	const body: Record<string, unknown> = { name: t(f.name) };
	if (f.companyId) body.company_id = f.companyId;
	else if (f.picked) body.company_id = f.picked.id;
	else if (t(f.company)) {
		body.company_name = t(f.company);
		const company: Record<string, string> = {};
		if (t(f.website)) company.website = t(f.website);
		if (t(f.companyLocation)) company.location = t(f.companyLocation);
		if (Object.keys(company).length) body.company = company;
		if (f.checkCompany) body.check_company = true;
	}
	if (t(f.jobTitle)) body.job_title = t(f.jobTitle);
	const numbers = f.phones.map(t).filter(Boolean);
	if (numbers.length) {
		body.phones = numbers.map((raw, i) => ({ raw, is_main: i === 0 }));
		if (f.checkPhones) body.check_phones = true;
	}
	if (t(f.email)) body.email = t(f.email);
	if (t(f.linkedin)) body.linkedin_url = t(f.linkedin);
	if (t(f.location)) body.location = t(f.location);
	if (t(f.source) && t(f.source) !== ADDED_BY_HAND) body.data_source = t(f.source);
	if (t(f.note)) body.note = t(f.note);
	if (f.next.on) {
		body.next_action = {
			on: f.next.on,
			action: f.next.action,
			...(f.next.time ? { time: `${f.next.time}:00` } : {}),
			...(t(f.next.waitingFor) ? { waiting_for: t(f.next.waitingFor) } : {})
		};
	}
	if (powers.assign) {
		if (f.rep && f.rep !== REP_POOL) body.owner_id = f.rep;
		if (f.list) body.list_id = f.list;
	}
	return body;
}

/** The line under the dialog's title: a rep's own adds are theirs. */
export function addLeadDescription(powers: AddLeadPowers): string | undefined {
	return powers.assign ? undefined : 'It will be your lead.';
}

/** The toast after Add from a lead page, where the page stays: "Priya Shah added". */
export function addedText(name: string): string {
	return name.trim() ? `${name.trim()} added` : 'Lead added';
}
