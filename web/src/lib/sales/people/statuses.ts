/** The studio's statuses, fetched once per page visit by whoever needs them first. */
import { api } from '$lib/api/client';
import type { StatusesResponse } from './types';

let cached: Promise<StatusesResponse> | null = null;

export function loadStatuses(fetchFn: typeof fetch = fetch, fresh = false): Promise<StatusesResponse> {
	if (!cached || fresh) {
		cached = api(fetchFn, '/api/sales/statuses').then(async (res) => {
			if (!res.ok) {
				cached = null;
				throw new Error(String(res.status));
			}
			return (await res.json()) as StatusesResponse;
		});
	}
	return cached;
}

export function forgetStatuses(): void {
	cached = null;
}
