<script lang="ts">
	/**
	 * Mounted once in the signed-in layout for people in sales (contract C6): draws the wrap-up
	 * card for the pending call, or the pill when it has been shrunk. Owner: lane A. State lives in `wrapUp` (frozen).
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import { toast } from '$lib/ui/toast.svelte';
	import { wrapUp } from '../wrapup.svelte';
	import WrapUpCard from './WrapUpCard.svelte';
	import WrapUpPill from './WrapUpPill.svelte';
	import type { PersonDetail } from './types';

	const pending = $derived(wrapUp.pending);

	// A "Call from my phone" wrap-up is kept in this browser, so a reload or a phone discarding
	// the tab during the call does not lose it (review P8). One kept too long is not brought
	// back, but the rep is told, never left to find out.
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
	let expanded = $state(true);
	let person = $state<PersonDetail | null>(null);
	let loadedFor = '';

	// A new pending call opens its card at full size and fetches the person for its heading.
	$effect(() => {
		const p = pending;
		if (!p) {
			loadedFor = '';
			person = null;
			return;
		}
		expanded = true;
		if (loadedFor === p.personId) return;
		loadedFor = p.personId;
		person = null;
		void api(fetch, `/api/sales/people/${p.personId}`)
			.then(async (res) => {
				if (res.ok && loadedFor === p.personId) person = (await res.json()) as PersonDetail;
			})
			.catch(() => {});
	});
</script>

{#if pending}
	<!-- Shrunk, the card stays mounted (hidden): the status, remark and day chosen are kept. -->
	<WrapUpCard {pending} {person} {expanded} onshrink={() => (expanded = false)} />
	{#if !expanded}
		<WrapUpPill onopen={() => (expanded = true)} />
	{/if}
{/if}
