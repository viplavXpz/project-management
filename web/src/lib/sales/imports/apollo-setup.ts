import { api } from '$lib/api/client';

/** Whether Apollo is set up, known before the page draws (no call to Apollo): the setup checklist
 *  (`GET /api/setup`, the "apollo" item, which a person with `sales.import` is given). `null` when it
 *  cannot be told (then the buttons stay as they were and the server answers on a press). */
export async function apolloSetUp(
	fetchFn: typeof fetch,
	cookie: string | null
): Promise<boolean | null> {
	try {
		const res = await api(fetchFn, '/api/setup', { cookie });
		if (!res.ok) return null;
		const items = ((await res.json()) as { items?: { id: string; done: boolean }[] }).items ?? [];
		const item = items.find((i) => i.id === 'apollo');
		return item ? item.done : null;
	} catch {
		return null;
	}
}
