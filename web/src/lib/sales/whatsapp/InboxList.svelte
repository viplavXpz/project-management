<script lang="ts" module>
	import { FILTER_LABEL } from './inbox';
	import type { InboxChannel, InboxFilter } from './types';

	export const CHANNELS: { value: InboxChannel | null; label: string }[] = [
		{ value: null, label: 'All' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' },
		{ value: 'call', label: 'Calls' }
	];

	/**
	 * What an empty list says (round 7, 4.7). The plain view (and Everyone) hides nothing: "You are
	 * all caught up". A channel, Mine or Unassigned may hide waiting messages, so it names what it
	 * shows and offers "Show all" (which keeps Everyone, and drops the rest).
	 */
	export function emptyFor(
		filter: InboxFilter,
		channel: InboxChannel | null
	): { line: string; showAll: { filter: InboxFilter; channel: null } | null } {
		const narrowView = filter === 'mine' || filter === 'unassigned';
		if (!channel && !narrowView) return { line: 'Nothing is waiting. You are all caught up.', showAll: null };
		const parts = [channel ? CHANNELS.find((c) => c.value === channel)?.label : null, filter === 'usual' ? null : FILTER_LABEL[filter]].filter(Boolean);
		return {
			line: `Nothing waiting under ${parts.join(' · ')}.`,
			showAll: { filter: filter === 'all' ? 'all' : 'usual', channel: null }
		};
	}
</script>

<script lang="ts">
	/** The Inbox rows, oldest waiting first, with the view and channel filters above them. */
	import { goto } from '$app/navigation';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { ACTIVITY_ICON } from '../people/activity';
	import { channelsText, filtersFor, ownerTag, waitingLine, waitLevel } from './inbox';
	import type { InboxItem } from './types';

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
		/** The signed-in person: their own rows carry no owner tag. */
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

	const empty = $derived(emptyFor(filter, channel));
	const showAll = $derived.by(() => {
		const to = empty.showAll;
		return to ? { label: 'Show all', onclick: () => void goto(href({ ...to, person: null })) } : undefined;
	});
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
		<!-- A filter that may hide waiting messages says so, with "Show all" (round 7, 4.7). -->
		<EmptyState
			line={empty.line}
			action={showAll}
			testid="inbox-empty"
		/>
	{:else}
		<p class="muted order" data-testid="inbox-order">Oldest waiting first.</p>
		<div class="rows">
		<ul>
			{#each items as it (it.person_id)}
				{@const tag = ownerTag(it, meId)}
				{@const level = waitLevel(it.waiting_since)}
				<li class:takes={tag?.kind === 'open' && !!onclaim}>
					<a class="row" href={href({ person: it.person_id })} aria-current={it.person_id === selected ? 'true' : undefined} data-sveltekit-reset={keepPlace ? 'false' : undefined} data-testid="inbox-row">
						<span class="top">
							<strong class="name">{it.name}</strong>
							<span class="channels" aria-hidden="true">
								{#each it.channels as c (c.channel)}<Icon path={ACTIVITY_ICON[c.channel]} size={14} />{/each}
							</span>
							<span class="sr-only">{channelsText(it)}</span>
							<span class="wait {level}">{waitingLine(it.waiting_since)}</span>
						</span>
						<!-- One line: who it belongs to when not the viewer, the company, the newest words. -->
						<span class="line">
							{#if tag}<span class="owner {tag.kind}" data-testid="inbox-owner">{tag.text}</span>{' · '}{/if}{#if it.company_name}<span>{it.company_name}</span>{/if}{#if it.preview}{it.company_name ? ' · ' : ''}<span class="preview">{it.preview}</span>{/if}
						</span>
					</a>
					{#if tag?.kind === 'open' && onclaim}
						<button type="button" class="btn quiet small take" aria-label="Take {it.name}" onclick={() => onclaim?.(it.person_id)} data-testid="inbox-take">Take it</button>
					{/if}
				</li>
			{/each}
		</ul>
		{#if hasMore}
			<button type="button" class="btn quiet more" disabled={loadingMore} onclick={() => onmore?.()}>{loadingMore ? 'Loading…' : 'Show more'}</button>
		{/if}
		</div>
	{/if}
</div>

<style>
	.list {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	/* The four chips stay on one line on a phone (round 7, 4.7): a little less padding, and they
	   scroll sideways rather than wrap if the text is enlarged. */
	.filters {
		display: flex;
		flex-wrap: nowrap;
		gap: var(--space-1);
		overflow-x: auto;
		scrollbar-width: none;
	}
	.filters .choice {
		flex: none;
	}
	@media (max-width: 480px) {
		.filters .choice {
			padding-inline: 10px;
		}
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
		bottom: var(--space-1);
		z-index: 1;
	}
	.takes .line {
		padding-right: 5.5rem;
	}
	.owner {
		font: var(--t-tiny);
		font-weight: 600;
		color: var(--text-2);
	}
	.owner.open {
		color: var(--warning);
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
		grid-template-columns: minmax(0, 1fr);
	}
	.row {
		display: flex;
		flex-direction: column;
		justify-content: center;
		gap: 2px;
		padding: var(--space-2) var(--space-3);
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
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.name,
	.line {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.name {
		min-width: 0;
	}
	.channels {
		display: inline-flex;
		flex: none;
		gap: var(--space-1);
		color: var(--text-2);
	}
	.wait {
		flex: none;
		margin-left: auto;
		white-space: nowrap;
		font: var(--t-tiny);
	}
	.line {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.rows {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	/* Beside the conversation the rows scroll by themselves, under the filters. */
	@media (min-width: 52.01rem) {
		.list {
			flex: 1;
			min-height: 0;
		}
		.rows {
			flex: 1;
			min-height: 0;
			overflow-y: auto;
		}
	}
	.more {
		flex: none;
		align-self: center;
	}
</style>
