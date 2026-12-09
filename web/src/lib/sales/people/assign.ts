/** Moving people and companies by hand (design §5, §9.2: the sales lead "can still assign or move
 *  people by hand, singly or in bulk, from People"). Pure, so it runs in the unit tests. */
import type { Option } from '$lib/ui/types';

/** The choice that gives them back to the unassigned pool. */
export const POOL = 'pool';

/** Whether this person moves people by hand: the sales lead or Admin (`sales.assign`, and
 *  `sales.see_all` to see the people to move). */
export function canAssign(me: { sales_caps?: string[] }): boolean {
	const caps = me.sales_caps ?? [];
	return caps.includes('sales.assign') && caps.includes('sales.see_all');
}

/** Each rep, then "Nobody (unassigned)". */
export function moveOptions(reps: { user_id: string; name: string }[]): Option[] {
	return [...reps.map((r) => ({ value: r.user_id, label: r.name })), { value: POOL, label: 'Nobody (unassigned)' }];
}

/** The body of `POST /api/sales/assign`. */
export function assignBody(
	what: { personIds?: string[]; companyIds?: string[] },
	choice: string
): { person_ids: string[]; company_ids: string[]; to: string | null } {
	return { person_ids: what.personIds ?? [], company_ids: what.companyIds ?? [], to: choice === POOL ? null : choice };
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** "2 people moved to Asha", "1 company is unassigned now". */
export function movedText(done: { people: number; companies: number }, repName: string | null): string {
	const what = [
		...(done.companies ? [count(done.companies, 'company', 'companies')] : []),
		...(done.people ? [count(done.people, 'person', 'people')] : [])
	].join(' and ');
	if (repName) return `${what} moved to ${repName}`;
	const one = done.companies + done.people === 1;
	return `${what} ${one ? 'is' : 'are'} unassigned now`;
}

/** Who has the person: the rep's name, or "Unassigned". */
export function ownerText(p: { owner_name?: string | null }): string {
	return p.owner_name || 'Unassigned';
}
