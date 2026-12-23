<script lang="ts">
	/** The Inbox rows, oldest waiting first, with the view and channel filters above them. */
	import { goto } from '$app/navigation';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { channelsText, FILTER_LABEL, filtersFor, ownerTag, waitingLine, waitLevel } from './inbox';
	import type { InboxChannel, InboxFilter, InboxItem } from './types';

	let {
		items,
		selected,
		filter,
		channel,
		canSeeAll,
		meId = '',
		onclaim,
		hasMore = false,
		loadingMore = false,
		href,
		onmore,
		keepPlace = false
	}: {
		items: InboxItem[];
		selected: string | null;
		filter: InboxFilter;
		channel: InboxChannel | null;
		canSeeAll: boolean;
		/** The signed-in person, so a row can say "Yours". */
		meId?: string;
		/** "Take it" on an unassigned row, without opening it. */
		onclaim?: (personId: string) => void;
		hasMore?: boolean;
		loadingMore?: boolean;
		/** Where a row or a filter goes (keeps the other choices). */
		href: (o: { filter?: InboxFilter; channel?: InboxChannel | null; person?: string | null }) => string;
		onmore?: () => void;
		/** The list and the person side by side (a wide window): opening a row leaves the focus and
		 *  the scroll where the rep has them. A rep who is already writing in the box while the row
		 *  loads stays in it (by default SvelteKit blurs it and focuses the page when the load lands,
		 *  and what they type next goes nowhere). */
		keepPlace?: boolean;
	} = $props();

	const CHANNELS: { value: InboxChannel | null; label: string }[] = [
		{ value: null, label: 'All' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' },
		{ value: 'call', label: 'Calls' }
	];
</script>

<div class="list" data-testid="inbox-list">
	<!-- The view is one drop-down ("Showing: Mine and unassigned"), so the first message sits higher. -->
	<div class="show">
		<span class="show-label" aria-hidden="true">Showing</span>
		<div class="show-pick">
			<Select
				label="Showing"
				value={filter}
				options={filtersFor(canSeeAll).map((f) => ({ value: f, label: FILTER_LABEL[f] }))}
				onValueChange={(v) => void goto(href({ filter: v as InboxFilter, person: null }))}
				testid="inbox-view"
			/>
		</div>
	</div>
	<nav class="filters" aria-label="Inbox channel">
		{#each CHANNELS as c (c.label)}
			<a class="btn quiet choice" href={href({ channel: c.value, person: null })} aria-current={c.value === channel ? 'true' : undefined}>{c.label}</a>
		{/each}
	</nav>

	{#if items.length === 0}
		<!-- The page's one empty message (UI audit 23 Dec: the pane beside it no longer says it too). -->
		<EmptyState line="Nothing is waiting. You are all caught up." testid="inbox-empty" />
	{:else}
		<p class="muted order" data-testid="inbox-order">Oldest waiting first.</p>
		<ul>
			{#each items as it (it.person_id)}
				{@const tag = ownerTag(it, meId)}
				{@const level = waitLevel(it.waiting_since)}
				<li>
					<a class="row" href={href({ person: it.person_id })} aria-current={it.person_id === selected ? 'true' : undefined} data-sveltekit-reset={keepPlace ? 'false' : undefined} data-testid="inbox-row">
						<span class="top">
							<strong>{it.name}</strong>
							<span class="wait {level}">{waitingLine(it.waiting_since)}</span>
						</span>
						<!-- Company and channel on one line; who it belongs to beside them. -->
						<span class="muted small">{[it.company_name, channelsText(it)].filter(Boolean).join(' · ')}</span>
						{#if it.preview}<span class="preview">{it.preview}</span>{/if}
						<span class="owner {tag.kind}" data-testid="inbox-owner">{tag.text}</span>
					</a>
					{#if tag.kind === 'open' && onclaim}
						<button type="button" class="btn quiet small take" aria-label="Take {it.name}" onclick={() => onclaim?.(it.person_id)} data-testid="inbox-take">Take it</button>
					{/if}
				</li>
			{/each}
		</ul>
		{#if hasMore}
			<button type="button" class="btn quiet more" disabled={loadingMore} onclick={() => onmore?.()}>{loadingMore ? 'Loading…' : 'Show more'}</button>
		{/if}
	{/if}
</div>

<style>
	.list {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	.show {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.show-label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.show-pick {
		flex: 1 1 auto;
		min-width: 0;
	}
	.order {
		margin: 0;
		font: var(--t-label);
	}
	li {
		position: relative;
	}
	/* "Take it" sits at the row's bottom right, above the row's own link. */
	.take {
		position: absolute;
		right: var(--space-3);
		bottom: var(--space-2);
		z-index: 1;
	}
	.owner {
		font: var(--t-tiny);
		font-weight: 600;
		color: var(--text-2);
	}
	.owner.open {
		color: var(--warning);
	}
	.owner.mine {
		color: var(--text-strong);
	}
	.wait.late {
		color: var(--warning);
		font-weight: 600;
	}
	.wait.overdue {
		color: var(--danger);
		font-weight: 600;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
	}
	.row {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding: var(--space-3);
		border-bottom: 1px solid var(--border);
		text-decoration: none;
		color: var(--text);
		min-height: var(--hit);
	}
	.row:hover {
		background: var(--surface-2);
	}
	.row[aria-current='true'] {
		background: var(--surface-3);
	}
	.top {
		display: flex;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.wait,
	.small {
		font: var(--t-tiny);
	}
	.preview {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--text-2);
	}
	.more {
		align-self: center;
	}
</style>
