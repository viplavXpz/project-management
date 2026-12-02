/**
 * The dot on the initials: how many things are wrong, for Admins only. Read once from the system
 * report (`GET /api/admin/system`, an existing cheap read; see the app layout), and refreshed by
 * the Health page itself whenever it loads.
 */
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import { systemProblemCount } from './health';

export const healthDot = $state<{ count: number | null; at: number }>({ count: null, at: 0 });

/** The Health page has just counted everything (jobs and messages too): that wins for a minute. */
export function setHealthDot(count: number): void {
	healthDot.count = count;
	healthDot.at = Date.now();
}

/** Ask the system report. Offline or refused: the dot stays as it was. */
export async function refreshHealthDot(): Promise<void> {
	try {
		const res = await api(fetch, '/api/admin/system');
		if (!res.ok || Date.now() - healthDot.at < 60_000) return;
		healthDot.count = systemProblemCount((await res.json()) as components['schemas']['SystemView']);
	} catch {
		// The next visit asks again.
	}
}
