import type { LayoutServerLoad } from './$types';

/** WhatsApp, Facebook and Instagram open links in their own in-app browser. */
const IN_APP = /WhatsApp|FBAN|FBAV|Instagram/i;

export const load: LayoutServerLoad = ({ request }) => ({
	inApp: IN_APP.test(request.headers.get('user-agent') ?? '')
});
