import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** The invite address (old `/admin/people/invite` redirects here): inviting is a dialog over the People list. */
export const load: PageServerLoad = () => redirect(308, '/settings/people?invite=1');
