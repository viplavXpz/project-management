/** Small client helpers for the people pages. */
import { sendJson } from '$lib/api/client';

/** A PATCH of a person that carries the `updated_at` the page last saw, and keeps it current from
 *  each answer, so several edits in a row do not trip over each other. */
export function personPatcher(id: string, start: () => string) {
	let stamp: string | null = null;
	return {
		reset() {
			stamp = null;
		},
		async patch(fields: Record<string, unknown>): Promise<Response> {
			const res = await sendJson(fetch, 'PATCH', `/api/sales/people/${id}`, {
				updated_at: stamp ?? start(),
				...fields
			});
			if (res.ok) {
				const d = (await res.clone().json()) as { updated_at?: string };
				if (d.updated_at) stamp = d.updated_at;
			}
			return res;
		}
	};
}

export function companyPatcher(id: string, start: () => string) {
	let stamp: string | null = null;
	return {
		async patch(fields: Record<string, unknown>): Promise<Response> {
			const res = await sendJson(fetch, 'PATCH', `/api/sales/companies/${id}`, {
				updated_at: stamp ?? start(),
				...fields
			});
			if (res.ok) {
				const d = (await res.clone().json()) as { updated_at?: string };
				if (d.updated_at) stamp = d.updated_at;
			}
			return res;
		}
	};
}
