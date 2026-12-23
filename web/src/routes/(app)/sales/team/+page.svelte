<script lang="ts">
	// Owner: lane H. The team (design §9.4): the reps' day, cover for leave, moving a rep's leads.
	import { goto, invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { untrack } from 'svelte';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import CoverDialog from '$lib/sales/day/CoverDialog.svelte';
	import CoverList from '$lib/sales/day/CoverList.svelte';
	import HandOverDialog from '$lib/sales/day/HandOverDialog.svelte';
	import AlertList from '$lib/sales/lead/AlertList.svelte';
	import TeamBoard from '$lib/sales/lead/TeamBoard.svelte';
	import { makeThrottle, misfitLine, outsidePrefsLine, poolLine, poolsInOrder, sdrsWithoutMarket, REFETCH_EVERY_MS, type BoardRep, type BoardRepExtra, type BoardResponse } from '$lib/sales/lead/board';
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

	// Leads whose number or country does not fit their market; the line is left out if unread.
	// Read on opening and again on the live hints.
	let misfits = $state(0);
	async function readMisfits() {
		try {
			const res = await api(fetch, '/api/sales/people?f=market_fit:no&limit=1');
			if (res.ok) {
				const page = (await res.json()) as { matching?: number | null; total?: number | null };
				misfits = page.matching ?? 0;
			}
		} catch {
			/* keep what is shown */
		}
	}
	$effect(() => void readMisfits());

	$effect(() => onLive(['sales_board'], makeThrottle(() => void refetch(), REFETCH_EVERY_MS)));
	// A lead's number, country or market changed (one by one or by an import): count again.
	$effect(() => onLive(['sales_board', 'sales_person'], makeThrottle(() => void readMisfits(), REFETCH_EVERY_MS)));

	// Cover for leave and Move their leads to…: from a rep's "…" menu.
	let covering = $state<string | null>(null);
	let coverOpen = $state(false);
	let moving = $state<string | null>(null);
	let moveOpen = $state(false);
	const covered = $derived(data.reps.find((r) => r.user_id === covering));
	const leaving = $derived(data.reps.find((r) => r.user_id === moving));
	// What they own, from the board row, so the move dialog can say it (6.4).
	const owned = $derived.by(() => {
		const row = board.reps.find((r) => r.rep_id === moving) as (BoardRep & BoardRepExtra) | undefined;
		return row?.owned_people != null ? { people: row.owned_people, companies: row.owned_companies ?? 0 } : null;
	});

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

	// Settings > Team sends the lead here with `?move=<id>` when a "Takes leads" switch is refused
	// because the person still owns leads (UX review 1.3): the move dialog opens at once.
	$effect(() => {
		const id = page.url.searchParams.get('move');
		if (!id) return;
		untrack(() => open(id, 'move'));
		const url = new URL(page.url.href);
		url.searchParams.delete('move');
		void goto(url, { replaceState: true });
	});

	const changed = async () => {
		problem = '';
		await invalidate('app:sales_team');
	};
</script>

<!-- Any other click on the page (before its own action runs) clears the message; an action that
     finds the rep missing sets it again afterwards. -->
<svelte:window onclickcapture={() => (problem = '')} />

<svelte:head><title>Team board · Sales</title></svelte:head>

<PageHeader title="Team board" meta="How each rep's day is going." />
<AlertList alerts={board.alerts} />
{#if poolsInOrder(board.fresh_pools).length > 0}
	<!-- Each market's fresh pool, as the hand-out draws on it. -->
	<ul class="pools" aria-label="Fresh leads left" data-testid="fresh-pools">
		{#each poolsInOrder(board.fresh_pools) as p (p.market ?? 'none')}<li data-market={p.market ?? 'none'}>{poolLine(p)}</li>{/each}
	</ul>
{/if}
<FormMessage message={problem} {attempt} />
{#each sdrsWithoutMarket(data.reps) as r (r.user_id)}
	<p class="warn" data-testid="no-market">
		{r.name} has no market, so gets no hand-out. <a href="/settings/sales/team">Set it in Settings › Sales team</a>
	</p>
{/each}
{#if misfits > 0}
	<p class="warn" data-testid="market-misfits">{misfitLine(misfits)} <a href="/sales/people?f=market_fit:no">Check them</a></p>
{/if}
{#if outsidePrefsLine(board.preferences_outside_market)}
	<p class="warn" data-testid="prefs-outside-market">
		{outsidePrefsLine(board.preferences_outside_market)}. <a href="/settings/sales/team">Check them in Settings › Sales team</a>
	</p>
{/if}
<TeamBoard reps={board.reps} pickupDays={(board as BoardResponse & { pickup_days?: number }).pickup_days} oncover={(id) => open(id, 'cover')} onmove={(id) => open(id, 'move')} />
<CoverList covers={data.covers} onchanged={changed} />

{#if covered}
	<CoverDialog bind:open={coverOpen} {covered} reps={data.reps} onsaved={changed} />
{/if}
{#if leaving}
	<HandOverDialog bind:open={moveOpen} {leaving} {owned} reps={data.reps} onsaved={changed} />
{/if}

<style>
	.pools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-5);
		margin: 0 0 var(--space-3);
		padding: 0;
		list-style: none;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		margin: 0 0 var(--space-3);
		color: var(--warning);
	}
</style>
