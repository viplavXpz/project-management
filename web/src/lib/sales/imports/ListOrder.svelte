<script lang="ts">
	/**
	 * The import lists (the owner, 27 Dec 2026). The calling order first: fresh people are taken
	 * from the top list first; move a list with its arrows, or Move to top in its "…" menu. Saved
	 * at once. Under it, folded: "Used up" (no fresh lead left to hand out, an empty list too; a
	 * list is back in the order by itself once it has one) and "Archived" (out of the order, hands
	 * out nothing). The group comes from the server on every read.
	 *
	 * The arrows swap two lists of the order and send the whole order back, used-up and archived
	 * lists in their slots, so those keep their places and come back where they were. Move to top
	 * puts a list above every list. A list's name opens People filtered to it.
	 */
	import { invalidateAll } from '$app/navigation';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Meter from '$lib/ui/Meter.svelte';
	import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { archiveList, refusal, saveOrder } from './api';
	import ListMarketDialog from './ListMarketDialog.svelte';
	import ListRenameDialog from './ListRenameDialog.svelte';
	import { freshLine, groups, listDetail, listPeopleHref, swapIn, toTop } from './order';
	import type { ListView } from './types';

	let { lists }: { lists: ListView[] } = $props();

	/** The whole order while a move is being saved (shown at once), else the server's. */
	let pending = $state<string[] | null>(null);
	let message = $state('');
	let busy = $state(false);
	let announce = $state('');
	let usedUpFolded = $state(true);
	let archivedFolded = $state(true);
	/** The list whose market is being changed, or that is being renamed. */
	let changing = $state<ListView | null>(null);
	let renaming = $state<ListView | null>(null);

	const all = $derived(pending ?? lists.map((l) => l.id));
	const byId = $derived(new Map(lists.map((l) => [l.id, l])));
	const shown = $derived(groups(all.map((id) => byId.get(id)).filter((l): l is ListView => !!l)));

	async function save(next: string[], said: string) {
		if (busy) return;
		busy = true;
		message = '';
		pending = next;
		try {
			const res = await saveOrder(fetch, next);
			if (res.ok) {
				await invalidateAll();
				announce = said;
			} else message = await refusal(res);
		} catch {
			message = NETWORK_ERROR;
		} finally {
			pending = null;
			busy = false;
		}
	}

	function step(i: number, d: -1 | 1) {
		const order = shown.order;
		const me = order[i];
		const other = order[i + d];
		if (!me || !other) return;
		void save(swapIn(all, me.id, other.id), `${me.name} moved ${d < 0 ? 'up' : 'down'} to place ${i + d + 1} of ${order.length}.`);
	}

	function top(l: ListView) {
		const next = toTop(all, l.id);
		if (next === all) return;
		void save(next, `${l.name} moved to the top.`);
	}

	async function archive(l: ListView, archived: boolean) {
		if (busy) return;
		busy = true;
		message = '';
		try {
			const res = await archiveList(fetch, l.id, archived);
			if (res.ok) {
				toast(archived ? `${l.name} archived` : `${l.name} is back`);
				await invalidateAll();
			} else message = await refusal(res);
		} catch {
			message = NETWORK_ERROR;
		} finally {
			busy = false;
		}
	}

	function menu(l: ListView, inOrder: boolean, first: boolean): MenuEntry[] {
		const items: MenuEntry[] = [];
		if (inOrder) items.push({ label: 'Move to top', onselect: () => top(l), disabled: first || busy });
		items.push({ label: 'Rename…', onselect: () => (renaming = l) }, { label: 'Change market…', onselect: () => (changing = l) });
		// Greyed while a move or another archive is saved: pressed then, it would do nothing.
		items.push(l.section === 'archived' ? { label: 'Unarchive', onselect: () => archive(l, false), disabled: busy } : { label: 'Archive', onselect: () => archive(l, true), disabled: busy });
		return items;
	}
</script>

{#snippet info(l: ListView)}
	<span class="counts">{listDetail(l)}</span>
	<span class="fresh" data-testid="list-fresh">
		<span class="bar"><Meter value={l.fresh_left ?? 0} max={l.people} label="Fresh leads left in {l.name}" valuetext={freshLine(l.fresh_left ?? 0, l.people)} /></span>
		<span>{freshLine(l.fresh_left ?? 0, l.people)}</span>
	</span>
{/snippet}

<section class="lists" aria-labelledby="lists-h" data-testid="list-order">
	<h2 id="lists-h">Calling order of lists</h2>
	<p class="hint">Fresh people are taken from the top list first. A new list goes to the top. A list with no fresh people left moves to Used up by itself.</p>
	<FormMessage {message} />
	<p class="sr-only" role="status">{announce}</p>
	<List label="Lists in order" count={shown.order.length} hideLabel>
		{#each shown.order as l, i (l.id)}
			<ListRow name={l.name} href={listPeopleHref(l.id)} testid="list-row" menu={menu(l, true, i === 0)} statusWidth="5.5rem">
				{#snippet detail()}{@render info(l)}{/snippet}
				{#snippet lead()}<span class="rank">{i + 1}</span>{/snippet}
				{#snippet status()}
					<span class="arrows">
						<button type="button" class="arrow" aria-label="Move {l.name} up" aria-disabled={busy || i === 0 ? 'true' : undefined} onclick={() => i > 0 && step(i, -1)} data-testid="list-up">
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M6 15l6-6 6 6" /></svg>
						</button>
						<button type="button" class="arrow" aria-label="Move {l.name} down" aria-disabled={busy || i === shown.order.length - 1 ? 'true' : undefined} onclick={() => i < shown.order.length - 1 && step(i, 1)} data-testid="list-down">
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M6 9l6 6 6-6" /></svg>
						</button>
					</span>
				{/snippet}
			</ListRow>
		{/each}
		{#snippet empty()}<EmptyState line={lists.length ? 'No list has fresh people left. Import a list to add some.' : 'No lists yet. A list is made by an import.'} />{/snippet}
	</List>
	{#if shown.usedUp.length}
		<List label="Used up" level={3} count={shown.usedUp.length} note="no fresh people left" foldable bind:folded={usedUpFolded} testid="lists-used-up">
			{#each shown.usedUp as l (l.id)}
				<ListRow name={l.name} href={listPeopleHref(l.id)} testid="list-used-up-row" menu={menu(l, false, false)}>
					{#snippet detail()}{@render info(l)}{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
	{#if shown.archived.length}
		<List label="Archived" level={3} count={shown.archived.length} note="hand out no leads" foldable bind:folded={archivedFolded} testid="lists-archived">
			{#each shown.archived as l (l.id)}
				<ListRow name={l.name} href={listPeopleHref(l.id)} testid="list-archived-row" menu={menu(l, false, false)}>
					{#snippet detail()}{@render info(l)}{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
</section>

{#if changing}
	{#key changing.id}
		<ListMarketDialog list={changing} onclose={() => (changing = null)} />
	{/key}
{/if}
{#if renaming}
	{#key renaming.id}
		<ListRenameDialog list={renaming} onclose={() => (renaming = null)} />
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
	.counts {
		display: block;
	}
	.fresh {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-1);
		color: var(--text-2);
	}
	.bar {
		flex: none;
		width: 6rem;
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
