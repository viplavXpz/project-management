/** The SDRs with their markets (`GET /api/sales/reps`), for the pickers that label them; none
 *  when they cannot be read (the pickers then show the plain names). */
import { api } from '$lib/api/client';
import type { MarketRep } from '../market';

export async function loadMarketReps(): Promise<MarketRep[]> {
	try {
		const res = await api(fetch, '/api/sales/reps');
		if (!res.ok) return [];
		return ((await res.json()) as { reps?: MarketRep[] }).reps ?? [];
	} catch {
		return [];
	}
}
