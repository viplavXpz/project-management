import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Person = components['schemas']['PersonPrivacyView'];
type User = components['schemas']['AdminUserView'];

/** A person's data (Plan 8 H5): `users.manage` only; the API answers 404 to anyone else. */
export const load: PageServerLoad = async ({ fetch, request, params, parent }) => {
	const { me } = await parent();
	if (!me.studio_caps.includes('users.manage')) error(404, 'Not found');
	const person = await adminGet<Person>(fetch, request, `/api/admin/people/${encodeURIComponent(params.id)}/privacy`);
	if (!person) error(404, 'Not found');
	// Who they are (email, role, last sign-in) comes from the people list: the privacy view holds only the name.
	const users = (await adminGet<User[]>(fetch, request, '/api/admin/users', { optional: true })) ?? [];
	const who = users.find((u) => u.id === person.id) ?? null;
	return { person, who, self: person.id === me.user_id, previewing: !!me.preview_of, width: 'read' as const };
};
