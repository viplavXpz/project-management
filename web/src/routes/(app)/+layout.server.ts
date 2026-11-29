import { redirect } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** Everything under `(app)` needs a signed-in person; anyone else goes to sign-in and back. */
export const load: LayoutServerLoad = ({ locals, url }) => {
	if (!locals.me) {
		redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	}
	return { me: locals.me };
};
