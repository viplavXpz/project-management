<script lang="ts">
	// Owner: lane H. The team (design §9.4): the reps' day, cover for leave, moving a rep's leads.
	import { invalidate } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import CoverDialog from '$lib/sales/day/CoverDialog.svelte';
	import CoverList from '$lib/sales/day/CoverList.svelte';
	import HandOverDialog from '$lib/sales/day/HandOverDialog.svelte';
	import AlertList from '$lib/sales/lead/AlertList.svelte';
	import TeamBoard from '$lib/sales/lead/TeamBoard.svelte';
	import { makeThrottle, REFETCH_EVERY_MS, type BoardResponse } from '$lib/sales/lead/board';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	// What the last live refetch brought; until then, what the page loaded with.
	let fresh = $state<BoardResponse | null>(null);
	const board = $derived(fresh ?? data.board);

	async function refetch() {
		try {
			const res = await api(fetch, '/api/sales/board');
			if (res.ok) fresh = (await res.json()) as BoardResponse;
		} catch {
			// Keep showing what is here; the next hint tries again.
		}
	}

	$effect(() => onLive(['sales_board'], makeThrottle(() => void refetch(), REFETCH_EVERY_MS)));

	// Cover for leave and Move their leads to…: from a rep's "…" menu.
	let covering = $state<string | null>(null);
	let coverOpen = $state(false);
	let moving = $state<string | null>(null);
	let moveOpen = $state(false);
	const covered = $derived(data.reps.find((r) => r.user_id === covering));
	const leaving = $derived(data.reps.find((r) => r.user_id === moving));

	const changed = async () => {
		await invalidate('app:sales_team');
	};
</script>

<svelte:head><title>Team · Sales</title></svelte:head>

<PageHeader title="Team" meta="How each rep's day is going." />
<AlertList alerts={board.alerts} />
<TeamBoard
	reps={board.reps}
	oncover={(id) => {
		covering = id;
		coverOpen = true;
	}}
	onmove={(id) => {
		moving = id;
		moveOpen = true;
	}}
/>
<CoverList covers={data.covers} onchanged={changed} />

{#if covered}
	<CoverDialog bind:open={coverOpen} {covered} reps={data.reps} onsaved={changed} />
{/if}
{#if leaving}
	<HandOverDialog bind:open={moveOpen} {leaving} reps={data.reps} onsaved={changed} />
{/if}
