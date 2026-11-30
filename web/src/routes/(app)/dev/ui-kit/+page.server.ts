import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** Dev-only showcase of the UI kit (src/lib/ui), used by tests/e2e/ui-kit.spec.ts: it exists only
 *  when the server runs with `PUBLIC_TEST_HARNESS=1`, and is a plain 404 everywhere else. */
export const load: PageServerLoad = () => {
	if (process.env.PUBLIC_TEST_HARNESS !== '1') error(404, 'Not Found');
	return {};
};
