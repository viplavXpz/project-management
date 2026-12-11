import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** The old address: inviting is a dialog over the People list. */
export const load: PageServerLoad = () => redirect(308, '/admin/people?invite=1');
