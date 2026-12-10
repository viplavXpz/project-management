/**
 * The page this tab was on before the current one, for the back link (`back.ts`). `trackBack()`
 * runs once in the signed-in layout; until the first in-app navigation, and after the browser's own
 * Back or Forward, nothing is known, so the back link goes to the page's parent.
 */
import { afterNavigate } from '$app/navigation';

export const trail = $state<{ previous: string | null }>({ previous: null });

export function trackBack(): void {
	afterNavigate((nav) => {
		if (nav.type === 'popstate' || !nav.from || !nav.to) {
			trail.previous = null;
			return;
		}
		// A filter or a tab changing the address of the same page is not a place left behind.
		if (nav.from.url.pathname === nav.to.url.pathname) return;
		trail.previous = nav.from.url.href;
	});
}
