import { redirect } from '@sveltejs/kit';
import { safeReturnTo } from '$lib/auth/return-to';
import type { PageServerLoad } from './$types';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Without a code request to answer, this page has nothing to offer: back to sign-in. */
export const load: PageServerLoad = ({ url }) => {
	if (!UUID.test(url.searchParams.get('challenge') ?? '')) {
		const returnTo = safeReturnTo(url.searchParams.get('return_to'));
		redirect(303, `/sign-in?return_to=${encodeURIComponent(returnTo)}`);
	}
};
