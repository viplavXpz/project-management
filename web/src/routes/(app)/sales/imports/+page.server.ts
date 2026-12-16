import { adminGet } from '$lib/admin/load';
import { apolloSetUp } from '$lib/sales/imports/apollo-setup';
import type { ImportView, ListView } from '$lib/sales/imports/types';
import type { PageServerLoad } from './$types';

/** The imports so far and the lists. Needs `sales.import`: anyone else gets the not-found page. */
export const load: PageServerLoad = async ({ fetch, request, depends }) => {
	// A running import tells everyone who may see it (live topic `sales_board`) after each batch.
	depends('app:sales_board');
	const imports = await adminGet<{ items: ImportView[] }>(fetch, request, '/api/sales/imports');
	const lists = await adminGet<{ items: ListView[] }>(fetch, request, '/api/sales/lists');
	return {
		imports: imports?.items ?? [],
		lists: lists?.items ?? [],
		apolloSetUp: await apolloSetUp(fetch, request.headers.get('cookie'))
	};
};
