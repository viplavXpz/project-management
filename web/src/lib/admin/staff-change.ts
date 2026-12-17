/**
 * Turning a freelancer into a staff member, and back (Admin > People). Pure, so it runs in the
 * unit test; the dialog and the row menu use these.
 */
import type { MenuEntry } from '$lib/ui/types';

export type StaffChange = 'staff' | 'freelancer';

type PersonLike = { id: string; side: string; is_freelancer: boolean; status?: string };
type RoleLike = { id: string; name: string; side: string; area?: string | null; project_scope?: string | null; builtin_key?: string | null };

/**
 * The row-menu entries for this person: "Make a staff member…" on a freelancer, "Make a freelancer…"
 * on a staff member, neither on the Admin's own row, on a client person or on someone deactivated.
 * `act` runs when one is chosen.
 */
export function staffChangeItems(person: PersonLike, me: { user_id: string }, act: (kind: StaffChange) => void = () => {}): MenuEntry[] {
	if (person.side !== 'studio' || person.id === me.user_id || person.status === 'deactivated') return [];
	return person.is_freelancer
		? [{ label: 'Make a staff member…', onselect: () => act('staff') }]
		: [{ label: 'Make a freelancer…', onselect: () => act('freelancer') }];
}

const studioArea = (r: RoleLike) => r.side === 'studio' && (r.area ?? 'studio') === 'studio';

/** The roles a staff member may hold: studio-area roles, not Freelancer. `within` is the viewer's own limit. */
export function staffRoles<R extends RoleLike>(roles: R[], within: (roleId: string) => boolean = () => true): R[] {
	return roles.filter((r) => studioArea(r) && r.builtin_key !== 'freelancer' && within(r.id));
}

/** The roles a freelancer may hold: studio-area roles that work on assigned projects only. */
export function freelancerRoles<R extends RoleLike>(roles: R[], within: (roleId: string) => boolean = () => true): R[] {
	return roles.filter((r) => studioArea(r) && r.project_scope === 'assigned' && within(r.id));
}

export const staffTitle = (name: string): string => `Make ${name} a staff member`;
export const freelancerTitle = (name: string): string => `Make ${name} a freelancer`;
export const staffBody = (email: string): string =>
	`They will sign in with Google on the Xperienz team tab, using ${email}. Their sign-in by code stops, and they are signed out now.`;
export const freelancerBody =
	'They will sign in with a code sent to their email or WhatsApp. Their Google sign-in stops, and they are signed out now.';
export const noEmailText = (name: string): string => `Add an email for ${name} first. Staff sign in with Google.`;
/** Said after the change, until the Admin dismisses it. */
export const staffNotice = (name: string, email: string): string => `Tell ${name} to sign in on the Xperienz team tab with ${email}.`;

/** The call to make: the route and its body. A freelancer needs the day their access ends. */
export function staffChangeRequest(kind: StaffChange, personId: string, roleId: string, endsOn: string): { path: string; body: Record<string, unknown> } {
	return kind === 'staff'
		? { path: `/api/admin/users/${personId}/make-staff`, body: { role_id: roleId } }
		: { path: `/api/admin/users/${personId}/make-freelancer`, body: { role_id: roleId, access_ends_on: endsOn } };
}

/** The button is ready when a role is chosen (and, for a freelancer, a date). */
export function staffChangeReady(kind: StaffChange, roleId: string, endsOn: string): boolean {
	return !!roleId && (kind === 'staff' || !!endsOn);
}
