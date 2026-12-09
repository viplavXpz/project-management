import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** `/sales` opens Today. */
export const load: PageServerLoad = () => {
	redirect(307, '/sales/today');
};
