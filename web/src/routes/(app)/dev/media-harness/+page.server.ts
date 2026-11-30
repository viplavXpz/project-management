import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** A test-only page for the player browser tests (Task 17): it exists only when the server runs
 *  with `PUBLIC_TEST_HARNESS=1`, and is a plain 404 everywhere else. Read at request time from
 *  the server's environment (SvelteKit 3 has no `$env` modules; this file never reaches the
 *  browser). */
export const load: PageServerLoad = () => {
	if (process.env.PUBLIC_TEST_HARNESS !== '1') error(404, 'Not Found');
	return {};
};
