import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** The old address: jobs, messages and system are one page, Health. */
export const load: PageServerLoad = () => redirect(308, '/admin/health');
