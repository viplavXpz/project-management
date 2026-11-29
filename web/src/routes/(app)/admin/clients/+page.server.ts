import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Company = components['schemas']['CompanyView'];

export const load: PageServerLoad = async ({ fetch, request }) => {
	const companies = (await adminGet<Company[]>(fetch, request, '/api/companies')) ?? [];
	return { companies };
};
