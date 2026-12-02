import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** The old address (messages and bookmarks have it): every file is on one page now. */
export const load: PageServerLoad = async ({ params }) => {
	redirect(307, `/projects/${params.id}/files#finals`);
};
