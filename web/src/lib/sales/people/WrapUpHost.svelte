<script lang="ts">
	/**
	 * Mounted once in the sales layout (contract C6): draws the wrap-up card for the pending call,
	 * or the pill when it has been shrunk. Owner: lane A. State lives in `wrapUp` (frozen).
	 */
	import { api } from '$lib/api/client';
	import { wrapUp } from '../wrapup.svelte';
	import WrapUpCard from './WrapUpCard.svelte';
	import WrapUpPill from './WrapUpPill.svelte';
	import type { PersonDetail } from './types';

	const pending = $derived(wrapUp.pending);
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
