/**
 * The routes' param matchers (SvelteKit 3: one `defineParams` here).
 * `page`: an address a page could have, for the signed-in area's catch-all Not found
 * (`routes/(app)/[...rest=page]`, see `isPageAddress`).
 */
import { defineParams } from '@sveltejs/kit/params';

// Kept here, with no imports: the build loads this file with Node, outside Vite, where neither
// $lib nor an extensionless relative path resolves.
/**
 * An address a page of the app could have, for the signed-in area's catch-all Not found
 * (`routes/(app)/[...rest=page]`). Never the API (Caddy and the dev proxy send it to the API, and
 * links to it, "Sign in with Google" and "Connect Google", must stay real page loads), the app's own
 * files, the static folders, the dev server's paths, a hidden path, or a file (anything with an
 * extension): the client router must not claim those links.
 */
export function isPageAddress(param: string): boolean {
	if (/^(api|_app|vendor|brand|node_modules|src)(\/|$)/.test(param)) return false;
	if (/(^|\/)[@.]/.test(param)) return false;
	const last = param.split('/').pop() ?? '';
	return !/\.[A-Za-z0-9]+$/.test(last);
}

export const params = defineParams({
	page: (param: string) => (isPageAddress(param) ? param : undefined)
});
