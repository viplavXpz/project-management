/**
 * The routes' param matchers (SvelteKit 3: one `defineParams` here).
 * `page`: an address a page could have, for the signed-in area's catch-all Not found
 * (`routes/(app)/[...rest=page]`, see `isPageAddress`).
 */
import { defineParams } from '@sveltejs/kit/params';
import { isPageAddress } from '$lib/routing/page-address';

export const params = defineParams({
	page: (param: string) => (isPageAddress(param) ? param : undefined)
});
