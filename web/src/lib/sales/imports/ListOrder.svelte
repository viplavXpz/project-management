<script lang="ts">
	/**
	 * The import lists in priority order: fresh people are taken from the top list first. Move a
	 * list with Move up and Move down in its row's "…" menu (the keyboard works there). Saved at once.
	 */
	import { invalidateAll } from '$app/navigation';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { refusal, saveOrder } from './api';
	import ListMarketDialog from './ListMarketDialog.svelte';
	import { listDetail, move } from './order';
	import type { ListView } from './types';

	let { lists }: { lists: ListView[] } = $props();

	let ids = $derived(lists.map((l) => l.id));
	let order = $state<string[] | null>(null);
	let message = $state('');
	let busy = $state(false);
	let announce = $state('');
	/** The list whose market is being changed. */
	let changing = $state<ListView | null>(null);

	const shown = $derived.by(() => {
		const current = order ?? ids;
		const byId = new Map(lists.map((l) => [l.id, l]));
		return current.map((id) => byId.get(id)).filter((l): l is ListView => !!l);
	});

	async function save(next: string[], said: string) {
		if (busy) return;
		busy = true;
		message = '';
		order = next;
		try {
			const res = await saveOrder(fetch, next);
			if (res.ok) {
				announce = said;
				await invalidateAll();
				order = null;
			} else {
				message = await refusal(res);
				order = null;
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
			order = null;
		} finally {
			busy = false;
		}
	}

	function step(i: number, d: -1 | 1) {
		const current = order ?? ids;
		const next = move(current, i, d);
		if (next === current) return;
		void save(next, `${shown[i]?.name} moved ${d < 0 ? 'up' : 'down'} to place ${i + d + 1} of ${current.length}.`);
	}
</script>

<section class="lists" aria-labelledby="lists-h" data-testid="list-order">
	<h2 id="lists-h">Calling order of lists</h2>
	<p class="hint">Each import makes one list. Fresh people are taken from the top list first. Use the arrows to move a list up or down.</p>
	<FormMessage {message} />
	<p class="sr-only" role="status">{announce}</p>
	<List label="Lists in order" count={shown.length} hideLabel>
		{#each shown as l, i (l.id)}
			<ListRow
				name={l.name}
				testid="list-row"
				detail={listDetail(l)}
				menu={[{ label: 'Change market…', onselect: () => (changing = l) }]}
				statusWidth="5.5rem"
			>
				{#snippet lead()}<span class="rank">{i + 1}</span>{/snippet}
				{#snippet status()}
					<span class="arrows">
						<button type="button" class="arrow" aria-label="Move {l.name} up" aria-disabled={busy || i === 0 ? 'true' : undefined} onclick={() => i > 0 && step(i, -1)} data-testid="list-up">
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M6 15l6-6 6 6" /></svg>
						</button>
						<button type="button" class="arrow" aria-label="Move {l.name} down" aria-disabled={busy || i === shown.length - 1 ? 'true' : undefined} onclick={() => i < shown.length - 1 && step(i, 1)} data-testid="list-down">
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M6 9l6 6 6-6" /></svg>
						</button>
					</span>
				{/snippet}
			</ListRow>
		{/each}
		{#snippet empty()}<EmptyState line="No lists yet. A list is made by an import." />{/snippet}
	</List>
</section>

{#if changing}
	{#key changing.id}
		<ListMarketDialog list={changing} onclose={() => (changing = null)} />
	{/key}
{/if}

<style>
	.lists {
		margin-top: var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-1);
	}
	.hint {
		margin: 0 0 var(--space-3);
		color: var(--text);
	}
	.rank {
		color: var(--text-2);
	}
	.arrows {
		display: inline-flex;
		gap: var(--space-1);
	}
	.arrow {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--hit-icon);
		height: var(--hit-icon);
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: none;
		color: var(--text-strong);
		cursor: pointer;
	}
	.arrow:hover {
		background: var(--surface-2);
	}
	.arrow[aria-disabled='true'] {
		opacity: 0.4;
		cursor: default;
	}
	.arrow:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
	/* On a phone the arrows go to the row's last line, under the detail, so the list's name has
	   the first line to itself (round 6, 5.9). */
	@media (max-width: 767px) {
		.lists :global(.row.has-lead.has-menu) {
			grid-template-columns: var(--hit) minmax(0, 1fr) var(--hit);
			grid-template-areas: 'lead name menu' 'lead detail menu' 'lead status menu';
		}
		.lists :global(.row .status) {
			justify-self: start;
			margin-top: var(--space-2);
		}
	}
</style>
