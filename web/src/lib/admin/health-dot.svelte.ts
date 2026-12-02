/**
 * The dot on the initials: how many things are wrong, for Admins only. Read once from the system
 * report (`GET /api/admin/system`, an existing cheap read; see the app layout), and refreshed by
 * the Health page itself whenever it loads.
 */
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import { systemProblemCount } from './health';

export const healthDot = $state<{ count: number | null }>({ count: null });

/** Ask the system report. Offline or refused: the dot stays as it was. */
export async function refreshHealthDot(): Promise<void> {
	try {
		const res = await api(fetch, '/api/admin/system');
		if (!res.ok) return;
		healthDot.count = systemProblemCount((await res.json()) as components['schemas']['SystemView']);
	} catch {
		// The next visit asks again.
	}
}
