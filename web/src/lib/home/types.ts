/**
 * The client's progress and home shapes (Plan 6), from the generated contract. What waits on
 * the client is decided once, on the server (`domain::needs_you`); the web only words it.
 */
import type { components } from '$lib/api/schema';

type S = components['schemas'];
export type ClientProgress = S['ClientProgress'];
/**
 * Part A's fix-round fields are optional here until the contract carries them: `client_lead_present`
 * (false: no active client lead could finish it, P-2) and `href` / `can_open` (false or no `href`:
 * the person cannot open the target, so no link, C-2).
 */
export type NeedItem = Omit<S['NeedItem'], 'href'> & {
	href?: string | null;
	can_open?: boolean | null;
	client_lead_present?: boolean | null;
};
export type NeedKind = S['NeedKind'];

// The client home (S4).
export type ClientHome = S['ClientHome'];
export type HomeProjectView = S['HomeProjectView'];
export type RecentEntry = S['RecentEntry'];
export type ProgressStep = S['ProgressStep'];
