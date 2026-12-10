/**
 * What the studio's controls inside a comment card need from the review page (Plan 4 Slice E).
 * The page provides it once with `setStudioContext`; `<StudioCardActions>` reads it, so
 * `CommentCard` needs no new props (it only gains the one `<StudioCardActions>` line).
 * Every field is a getter, so the card follows the page's live state.
 */
import { getContext, setContext } from 'svelte';

export interface StudioContext {
	readonly projectId: string;
	/** The signed-in studio person. */
	readonly me: string;
	/** `comment.assign`. */
	readonly mayAssign: boolean;
	/** `comment.resolve_any`. */
	readonly mayResolveAny: boolean;
	/** `comment.resolve_own` (only on comments assigned to `me`). */
	readonly mayResolveOwn: boolean;
	/** `people.view_artist_names`: the assignee list can be shown. */
	readonly canSeeNames: boolean;
	/** Rounds whose extra-round request a Lead Artist has not decided: their comments wait. */
	readonly waitingRounds: ReadonlySet<string>;
	/** After a write: the page refreshes its comment store. */
	readonly changed: () => void;
}

const KEY = Symbol('studio-card-context');

export function setStudioContext(ctx: StudioContext): void {
	setContext(KEY, ctx);
}

export function getStudioContext(): StudioContext | undefined {
	return getContext<StudioContext | undefined>(KEY);
}
