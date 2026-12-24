/**
 * The signed-in person the app's layout last drew, in this tab (browser only, never on the
 * server, where a module is shared by every request). The root error page reads it: a page that
 * failed while moving inside the app (a restart, a lost answer) is drawn inside the same menu, with
 * the way out it had (UI audit 24 Dec, no. 25). A reload starts empty, so a signed-out tab never
 * draws a menu.
 */
import { browser } from '$app/env';
import type { components } from '$lib/api/schema';

type Me = components['schemas']['MeResponse'];

let me = $state<Me | null>(null);

export const shownMe = {
	get value(): Me | null {
		return browser ? me : null;
	},
	note(person: Me | null | undefined) {
		if (browser) me = person ?? null;
	}
};
