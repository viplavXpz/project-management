import { adminGet } from '$lib/admin/load';
import type { ImportPersonLine, ImportView, ReviewItem } from '$lib/sales/imports/types';
import type { PageServerLoad } from './$types';

/** One import: progress, the rows waiting for a decision, and the people it made. */
export const load: PageServerLoad = async ({ fetch, request, params, depends }) => {
	// The job tells everyone who may see it after each batch (live topic `sales_board`).
	depends('app:sales_board');
	const job = await adminGet<ImportView>(fetch, request, `/api/sales/imports/${params.id}`);
	const review =
		job && job.review_open > 0
			? await adminGet<{ items: ReviewItem[] }>(fetch, request, `/api/sales/imports/${params.id}/review`)
			: null;
	const people = await adminGet<{ items: ImportPersonLine[]; next_cursor: string | null }>(
		fetch,
		request,
		`/api/sales/imports/${params.id}/people?kind=created`
	);
	return {
		job: job as ImportView,
		review: review?.items ?? [],
		people: people?.items ?? [],
		nextCursor: people?.next_cursor ?? null
	};
};
