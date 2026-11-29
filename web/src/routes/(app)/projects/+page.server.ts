import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** `/projects` is the projects home. */
export const load: PageServerLoad = () => {
	redirect(307, '/');
};
