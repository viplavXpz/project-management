<script lang="ts">
	// Owner: lane H. The team board (design §9.4).
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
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
</script>

<svelte:head><title>Team · Sales</title></svelte:head>

<PageHeader title="Team" meta="How each rep's day is going." />
<AlertList alerts={board.alerts} />
<TeamBoard reps={board.reps} />
