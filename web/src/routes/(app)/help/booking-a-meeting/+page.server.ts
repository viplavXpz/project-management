import { error } from '@sveltejs/kit';
import { usesSales } from '$lib/nav';
import type { PageServerLoad } from './$types';

/** A sales guide (UI round 2, no. 14): for people in sales only; anyone else gets not found. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!me || !usesSales(me)) error(404, 'Not found');
};
