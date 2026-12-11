import { error, redirect } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** Everything under `(app)` needs a signed-in person; anyone else goes to sign-in and back.
 *  When the API could not say who is signed in (a 5xx or no answer, as during a restart), the
 *  session may well be valid: show an error page, never the sign-in page.
 *  An address no page answers (the `[...rest=page]` route) is Not found for someone signed out, as before.
 *  Reading `url` re-runs this on every navigation, so the header and the preview banner always
 *  show who the session really is (a preview may have started or ended in another tab). */
export const load: LayoutServerLoad = ({ locals, url, route }) => {
	if (!locals.me) {
		if (locals.apiUnavailable) error(503, 'The portal is restarting, try again in a moment.');
		// An address no page answers stays the plain not-found page for someone signed out.
		if (route.id === '/(app)/[...rest=page]') error(404, 'Not found');
		redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	}
	void url.pathname;
	return { me: locals.me };
};
