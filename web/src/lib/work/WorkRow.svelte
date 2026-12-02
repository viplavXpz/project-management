<script lang="ts">
	/**
	 * One piece of the person's own work as a dense row: what it is and for which project, the
	 * dates with how much time is left, the client date, "Moved from ..." when a date moved, the
	 * status strip when allowed, and the links. Finished work stays in place, folded to its title,
	 * until the page is left.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { projectColour } from '$lib/schedule/colour';
	import { formatDayWithWeekday, formatRange } from '$lib/schedule/dates';
	import { clientDateLabel, doneHint, dueLabel, placeholderLabel, startLabel, STATUS_OPTIONS, type WorkStatusValue } from './labels';
	import StatusStrip from './StatusStrip.svelte';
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
</script>

<article class="row" class:done id="item-{item.id}" data-work-item={item.id} aria-label={`${item.name}, ${item.project.name}${done ? ', done' : ''}`}>
	<div class="what">
		<h3 data-focus-title>{item.name}</h3>
		<p class="meta">
			<span class="swatch" style:background={colour.bg} aria-hidden="true"></span>
			{item.project.name}{#if item.kind === 'task'}, task of {item.milestone.name}{/if}
		</p>
	</div>
	<div class="when">
		{#if placeholder}
			<p data-testid="dates-not-set">{placeholder}</p>
		{:else}
			<p class="num">{formatRange(item.start, item.end)} <span class="muted">{startLabel(item.start, today)}</span></p>
			<p class="due" class:overdue={item.end < today && !done && !item.with_client_since}>
				{#if done}Done{:else if item.with_client_since}<span data-testid="with-client">With the client since {formatDayWithWeekday(item.with_client_since)}</span>{:else}{dueLabel(item.end, today, item.working_days_left)}{/if}
				{#if item.agreed_date}<span class="muted">{clientDateLabel(item.agreed_date)}</span>{/if}
			</p>
			{#if moved}<p class="moved" data-testid="moved-dates">{moved}</p>{/if}
		{/if}
	</div>
	<div class="act">
		{#if item.can_set_status}
			<StatusStrip
				label={`Status of ${item.name}`}
				options={STATUS_OPTIONS.filter((o) => o.value !== 'done' || !hint)}
				value={status}
				{busy}
				onselect={(v) => void onstatus(v as WorkStatusValue)}
			/>
			{#if hint}<p class="hint" data-testid="done-hint">{hint}</p>{/if}
			<FormMessage message={error} />
		{:else}
			<p class="hint">Status: {STATUS_OPTIONS.find((o) => o.value === status)?.label}</p>
		{/if}
		<p class="links">
			<a href={item.links.project}>Open project</a>
			{#if item.links.delivery}<a href={item.links.delivery}>Add final files</a>{/if}
			{#if item.links.versions}<a href={item.links.versions}>Versions</a>{/if}
		</p>
	</div>
</article>

<style>
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 1.2fr);
		gap: var(--space-4) var(--space-5);
		padding: var(--space-4) 0;
		border-bottom: 1px solid var(--border);
		align-items: start;
	}
	.row:target {
		outline: 2px solid var(--focus);
		scroll-margin-top: 5rem;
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
		gap: var(--space-2);
		justify-items: start;
	}
	.links {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-4);
	}
	.links a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
	@media (max-width: 1023px) {
		.row {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-2);
		}
	}
</style>
