<script lang="ts">
	/**
	 * One piece of the person's own work as a row of a `List`: its name (the link to the project) and
	 * the project, the dates with how much time is left, the client date, "Moved from ..." when a
	 * date moved, the status as a dropdown when allowed, and the other links in the row's "..." menu.
	 * Finished work stays in place, folded to its title, until the page is left.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { projectColour } from '$lib/schedule/colour';
	import { formatDayWithWeekday, formatRange } from '$lib/schedule/dates';
	import { clientDateLabel, doneHint, dueLabel, placeholderLabel, startLabel, STATUS_OPTIONS, type WorkStatusValue } from './labels';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import type { WorkItemData } from './types';

	let {
		item,
		today,
		status,
		moved = null,
		error = '',
		busy = false,
		onstatus
	}: {
		item: WorkItemData;
		today: string;
		/** The status shown (what the person last set here, else the server's). */
		status: WorkStatusValue;
		/** "Moved from 8–11 Dec" while recent. */
		moved?: string | null;
		error?: string;
		busy?: boolean;
		/** Resolves to whether the change was saved. */
		onstatus: (status: WorkStatusValue) => Promise<boolean>;
	} = $props();

	const colour = $derived(projectColour(item.project.id));
	const done = $derived(status === 'done');
	const placeholder = $derived(placeholderLabel(item));
	const hint = $derived(doneHint(item));
	const kinds = $derived(STATUS_OPTIONS.filter((o) => o.value !== 'done' || !hint).map((o) => o.value as StatusKind));
	const more = $derived([
		...(item.links.delivery ? [{ label: 'Add final files', href: item.links.delivery }] : []),
		...(item.links.versions ? [{ label: 'Versions', href: item.links.versions }] : [])
	]);
</script>

<li class="row" class:done class:has-menu={more.length > 0}>
	<article class="in" id="item-{item.id}" data-work-item={item.id} aria-label={`${item.name}, ${item.project.name}${done ? ', done' : ''}`}>
		<div class="what">
			<h3 data-focus-title><a class="tap" href={item.links.project}>{item.name}</a></h3>
			<p class="meta">
				<span class="swatch" style:background={colour.bg} aria-hidden="true"></span>
				{item.project.name}{#if item.kind === 'task'}, task of {item.milestone.name}{/if}
			</p>
		</div>
		<div class="when">
			{#if placeholder}
				<p data-testid="dates-not-set">{placeholder}</p>
			{:else}
				<p class="num">{formatRange(item.start, item.end)}{#if startLabel(item.start, today)}<span class="muted">{` · ${startLabel(item.start, today)}`}</span>{/if}</p>
				<p class="due" class:overdue={item.end < today && !done && !item.with_client_since}>
					{#if done}Done{:else if item.with_client_since}<span data-testid="with-client">With the client since {formatDayWithWeekday(item.with_client_since)}</span>{:else}{dueLabel(item.end, today, item.working_days_left)}{/if}
					{#if item.agreed_date}<span class="muted">{` · ${clientDateLabel(item.agreed_date)}`}</span>{/if}
				</p>
				{#if moved}<p class="moved" data-testid="moved-dates">{moved}</p>{/if}
			{/if}
		</div>
		<div class="act">
			{#if item.can_set_status}
				<Status
					kind={status as StatusKind}
					label={`Status of ${item.name}`}
					options={kinds}
					disabled={busy}
					onchange={(k) => void onstatus(k as WorkStatusValue)}
				/>
				{#if hint}<p class="hint" data-testid="done-hint">{hint}</p>{/if}
				<FormMessage message={error} />
			{:else}
				<Status kind={status as StatusKind} />
			{/if}
		</div>
		{#if more.length > 0}
			<div class="menu"><OverflowMenu label="More for {item.name}" items={more} /></div>
		{/if}
	</article>
</li>

<style>
	.row {
		list-style: none;
		border-bottom: 1px solid var(--border);
	}
	/* Every row keeps the menu's column, so dates and statuses line up whether a row has one. */
	.in {
		display: grid;
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 11rem) var(--hit);
		gap: var(--space-2) var(--space-5);
		align-items: start;
		padding: var(--space-3) var(--space-4);
	}
	.has-menu .in {
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 11rem) var(--hit);
	}
	.in:target {
		outline: 2px solid var(--focus);
		scroll-margin-top: 5rem;
	}
	.in:hover {
		background: var(--surface-2);
	}
	.row.done h3 {
		text-decoration: line-through;
		text-decoration-thickness: 1px;
		color: var(--text-2);
	}
	h3 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	h3 a {
		color: inherit;
		text-decoration: none;
	}
	h3 a:hover {
		color: var(--text-strong);
	}
	p {
		margin: 0;
	}
	.meta,
	.hint,
	.when {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.swatch {
		display: inline-block;
		width: 10px;
		height: 10px;
		border-radius: 3px;
		margin-right: var(--space-1);
	}
	.when {
		display: grid;
		gap: 2px;
	}
	.due.overdue {
		color: var(--danger);
		font-weight: 600;
	}
	.moved {
		color: var(--warning);
	}
	.act {
		display: grid;
		gap: var(--space-1);
		justify-items: start;
	}
	.menu {
		justify-self: end;
	}
	@media (max-width: 1023px) {
		.in,
		.has-menu .in {
			grid-template-columns: minmax(0, 1fr) var(--hit);
			grid-template-areas: 'what menu' 'when when' 'act act';
		}
		.in:not(:has(.menu)) {
			grid-template-columns: minmax(0, 1fr);
			grid-template-areas: 'what' 'when' 'act';
		}
		.what {
			grid-area: what;
		}
		.when {
			grid-area: when;
		}
		.act {
			grid-area: act;
		}
		.menu {
			grid-area: menu;
		}
	}
</style>
