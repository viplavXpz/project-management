import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Calendar = components['schemas']['CalendarView'];

export const load: PageServerLoad = async ({ fetch, request }) => {
	const calendar = await adminGet<Calendar>(fetch, request, '/api/admin/calendar');
	return { calendar: calendar! };
};
