/**
 * The page this tab was on before the current one, for the back link (`back.ts`). `trackBack()`
 * runs once in the signed-in layout; until the first in-app navigation, and after the browser's own
 * Back or Forward, nothing is known, so the back link goes to the page's parent.
 */
import { afterNavigate } from '$app/navigation';
import { nextTrail, type Trail } from './back';

export const trail = $state<Trail>({ previous: null, extra: 0 });

export function trackBack(): void {
	afterNavigate((nav) => {
		Object.assign(trail, nextTrail(trail, { type: nav.type, from: nav.from?.url.href, to: nav.to?.url.href }));
	});
}
