import { redirect } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** Everything under `(app)` needs a signed-in person; anyone else goes to sign-in and back.
 *  Reading `url` re-runs this on every navigation, so the header and the preview banner always
 *  show who the session really is (a preview may have started or ended in another tab). */
export const load: LayoutServerLoad = ({ locals, url }) => {
	if (!locals.me) {
		redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	}
	void url.pathname;
	return { me: locals.me };
};
