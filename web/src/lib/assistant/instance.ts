import { api, sendJson } from '$lib/api/client';
import { guides } from '$lib/guides/run.svelte';
import { Assistant } from './store.svelte';

/** The helper of this tab: one conversation, in memory. */
export const assistant = new Assistant({
	call: (method, path, body) => (method === 'GET' ? api(fetch, path) : sendJson(fetch, 'POST', path, body)),
	context: () => ({ route: '/', title: 'the portal', guides: [] }),
	startGuide: (id) => guides.start(id)
});
