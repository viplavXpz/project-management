<script lang="ts">
	/** The Inbox rows, oldest waiting first, with the view and channel filters above them. */
	import { channelsText, FILTER_LABEL, filtersFor, waitingText } from './inbox';
	import type { InboxChannel, InboxFilter, InboxItem } from './types';

	let {
		items,
		selected,
		filter,
		channel,
		canSeeAll,
		hasMore = false,
		loadingMore = false,
		href,
		onmore
	}: {
		items: InboxItem[];
		selected: string | null;
		filter: InboxFilter;
		channel: InboxChannel | null;
		canSeeAll: boolean;
		hasMore?: boolean;
		loadingMore?: boolean;
		/** Where a row or a filter goes (keeps the other choices). */
		href: (o: { filter?: InboxFilter; channel?: InboxChannel | null; person?: string | null }) => string;
		onmore?: () => void;
	} = $props();

	const CHANNELS: { value: InboxChannel | null; label: string }[] = [
		{ value: null, label: 'All' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' },
		{ value: 'call', label: 'Calls' }
	];
</script>

<div class="list" data-testid="inbox-list">
	<nav class="filters" aria-label="Inbox view">
		{#each filtersFor(canSeeAll) as f (f)}
			<a class="chip" href={href({ filter: f, person: null })} aria-current={f === filter ? 'true' : undefined}>{FILTER_LABEL[f]}</a>
		{/each}
	</nav>
	<nav class="filters" aria-label="Inbox channel">
		{#each CHANNELS as c (c.label)}
			<a class="chip" href={href({ channel: c.value, person: null })} aria-current={c.value === channel ? 'true' : undefined}>{c.label}</a>
		{/each}
	</nav>

	{#if items.length === 0}
		<p class="muted empty" data-testid="inbox-empty">Nothing is waiting. You are all caught up.</p>
	{:else}
		<ul>
			{#each items as it (it.person_id)}
				<li>
					<a class="row" href={href({ person: it.person_id })} aria-current={it.person_id === selected ? 'true' : undefined} data-testid="inbox-row">
						<span class="top">
							<strong>{it.name}</strong>
							<span class="wait">{waitingText(it.waiting_since)}</span>
						</span>
						{#if it.company_name}<span class="muted small">{it.company_name}</span>{/if}
						<span class="muted small">{channelsText(it)}{it.unassigned ? ' · Unassigned' : ''}</span>
						{#if it.preview}<span class="preview">{it.preview}</span>{/if}
					</a>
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
	.chip {
		padding: var(--space-1) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		color: var(--text-2);
		text-decoration: none;
		font: var(--t-label);
	}
	.chip[aria-current='true'] {
		background: var(--surface-3);
		color: var(--text-strong);
		border-color: var(--control-line);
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
		min-height: 44px;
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
	.empty {
		margin: 0;
		padding: var(--space-4);
	}
	.more {
		align-self: center;
	}
</style>
