import { error } from '@sveltejs/kit';
import type { Actions, PageServerLoad } from './$types';

/** Any page address no page answers (`isPageAddress`, the matcher in `src/params.ts`): Not found inside the signed-in layout, so
 *  it keeps the shell (the sidebar or the top bar) and its ways out (UI redesign, "Not found,
 *  error"). Without it SvelteKit would draw the bare root error page. Every real page, and the old
 *  settings addresses' own redirect routes, are more specific and win. */
export const load: PageServerLoad = () => {
	error(404, 'Not found');
};

/** A form posted here is Not found too (a page without actions would answer 405). */
export const actions: Actions = {
	default: () => error(404, 'Not found')
};
