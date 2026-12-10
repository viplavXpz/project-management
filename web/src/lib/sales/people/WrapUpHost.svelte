<script lang="ts">
	/**
	 * Mounted once in the signed-in layout for people in sales (contract C6). The outcome form is
	 * part of the lead page now, so this host draws nothing: it keeps a "Call from my phone"
	 * outcome across a reload, tells the rep when one was never saved, and takes the rep to the
	 * lead whose outcome is still waiting (a reload, or signing in on another device), once.
	 * State lives in `wrapUp`.
	 */
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { toast } from '$lib/ui/toast.svelte';
	import { wrapUp } from '../wrapup.svelte';
	import { restoreTarget } from './outcome';

	onMount(() => {
		const userId = (page.data.me as { user_id?: string } | undefined)?.user_id ?? '';
		let storage: Storage | null = null;
		try {
			storage = window.localStorage;
		} catch {
			storage = null;
		}
		const r = wrapUp.remember(storage, userId);
		if (r.expired) {
			toast(`Your call to ${r.expired.name ?? 'a person'} from your phone was never wrapped up. Add a note on their page if it matters.`, { tone: 'warning', ms: 0 });
		}
		return () => wrapUp.remember(null, '');
	});

	// Each waiting outcome takes the rep to its lead once; after that the rep may look around
	// (Today shows the waiting outcome with a link back).
	let taken = '';
	$effect(() => {
		const p = wrapUp.pending;
		if (!p) {
			taken = '';
			return;
		}
		const id = `${p.personId}:${p.callId ?? ''}`;
		if (taken === id) return;
		const to = restoreTarget(p, page.url.pathname);
		taken = id;
		if (to) void goto(to);
	});
</script>
