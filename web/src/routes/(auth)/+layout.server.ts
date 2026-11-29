import { redirect } from '@sveltejs/kit';
import { safeReturnTo } from '$lib/auth/return-to';
import type { LayoutServerLoad } from './$types';

/** WhatsApp, Facebook and Instagram open links in their own in-app browser. */
const IN_APP = /WhatsApp|FBAN|FBAV|Instagram/i;

export const load: LayoutServerLoad = ({ request, locals, url }) => {
	// Someone already signed in has nothing to do here: send them on.
	if (locals.me) redirect(303, safeReturnTo(url.searchParams.get('return_to')));
	return { inApp: IN_APP.test(request.headers.get('user-agent') ?? '') };
};
