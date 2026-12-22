import { adminGet } from '$lib/admin/load';
import type { ImportPersonLine, ImportView, ReviewItem } from '$lib/sales/imports/types';
import type { FetchView } from '$lib/sales/imports/apollo-fetch';
import type { Market } from '$lib/sales/market';
import type { PageServerLoad } from './$types';

/** One import: progress, the rows waiting for a decision, and the people it made. */
export const load: PageServerLoad = async ({ fetch, request, params, depends }) => {
	// The job tells everyone who may see it after each batch (live topic `sales_board`).
	depends('app:sales_board');
	const job = await adminGet<ImportView>(fetch, request, `/api/sales/imports/${params.id}`);
	const review =
		job && job.review_open > 0
			? await adminGet<{ items: ReviewItem[]; safe_count?: number; market?: Market | null }>(fetch, request, `/api/sales/imports/${params.id}/review`)
			: null;
	const people = await adminGet<{ items: ImportPersonLine[]; next_cursor: string | null }>(
		fetch,
		request,
		`/api/sales/imports/${params.id}/people?kind=created`
	);
	// "Find numbers and emails": an Apollo import's newest search, and whether Apollo is set up.
	const apollo =
		job && job.source === 'apollo'
			? await adminGet<{ fetch: FetchView | null; set_up: boolean }>(fetch, request, `/api/sales/imports/${params.id}/apollo`)
			: null;
	return {
		apollo,
		job: job as ImportView,
		review: review?.items ?? [],
		safeCount: review?.safe_count ?? 0,
		reviewMarket: review?.market ?? job?.market ?? null,
		people: people?.items ?? [],
		nextCursor: people?.next_cursor ?? null
	};
};
