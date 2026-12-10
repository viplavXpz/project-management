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
	import FormMessage from '$lib/ui/FormMessage.svelte';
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

	// Said when the reps list is missing or lacks this person, instead of doing nothing.
	let problem = $state('');
	let attempt = $state(0);
	function open(id: string, what: 'cover' | 'move') {
		const rep = data.reps.find((r) => r.user_id === id);
		if (!rep) {
			const name = board.reps.find((r) => r.rep_id === id)?.name ?? 'This person';
			problem =
				data.reps.length === 0
					? 'The list of reps could not be loaded, so this cannot be done now. Reload the page and try again.'
					: `${name} is not in the list of reps, so this cannot be done now. Reload the page and try again.`;
			attempt++;
			return;
		}
		problem = '';
		if (what === 'cover') {
			covering = id;
			coverOpen = true;
		} else {
			moving = id;
			moveOpen = true;
		}
	}

	const changed = async () => {
		problem = '';
		await invalidate('app:sales_team');
	};
</script>

<!-- Any other click on the page (before its own action runs) clears the message; an action that
     finds the rep missing sets it again afterwards. -->
<svelte:window onclickcapture={() => (problem = '')} />

<svelte:head><title>Team · Sales</title></svelte:head>

<PageHeader title="Team" meta="How each rep's day is going." />
<AlertList alerts={board.alerts} />
<FormMessage message={problem} {attempt} />
<TeamBoard reps={board.reps} oncover={(id) => open(id, 'cover')} onmove={(id) => open(id, 'move')} />
<CoverList covers={data.covers} onchanged={changed} />

{#if covered}
	<CoverDialog bind:open={coverOpen} {covered} reps={data.reps} onsaved={changed} />
{/if}
{#if leaving}
	<HandOverDialog bind:open={moveOpen} {leaving} reps={data.reps} onsaved={changed} />
{/if}
