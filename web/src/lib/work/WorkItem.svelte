<script lang="ts">
	/**
	 * One piece of the person's own work (Plan 5 D15): project swatch and code, the milestone and
	 * task name, dates (or "Dates not set yet" for template dates), how much time is left, the
	 * client date, the status buttons when allowed, and the links. Finished work is greyed ("Done") and stays until the page is left.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { projectColour } from '$lib/schedule/colour';
	import { formatRange } from '$lib/schedule/dates';
	import { clientDateLabel, doneHint, dueLabel, placeholderLabel, startLabel, STATUS_OPTIONS, type WorkStatusValue } from './labels';
	import type { WorkItemData } from './types';

	let {
		item,
		today,
		status,
		error = '',
		busy = false,
		onstatus
	}: {
		item: WorkItemData;
		today: string;
		/** The status shown (what the person last set here, else the server's). */
		status: WorkStatusValue;
		error?: string;
		busy?: boolean;
		/** Resolves to whether the change was saved. */
		onstatus: (status: WorkStatusValue) => Promise<boolean>;
	} = $props();

	const colour = $derived(projectColour(item.project.id));
	const done = $derived(status === 'done');
	const placeholder = $derived(placeholderLabel(item));
	const hint = $derived(doneHint(item));
	const title = $derived(
		item.kind === 'task' ? `${item.name}` : item.name
	);
</script>

<article class="card" class:done id="item-{item.id}" data-work-item={item.id} aria-label={`${title}, ${item.project.code}${done ? ', done' : ''}`}>
	<header>
		<span class="swatch" style:background={colour.bg} aria-hidden="true"></span>
		<span class="code">{item.project.code}</span>
		<span class="project muted">{item.project.name}</span>
	</header>
	<h3 data-focus-title>{title}</h3>
	{#if item.kind === 'task'}
		<p class="muted of">Task of {item.milestone.name}</p>
	{/if}
	{#if placeholder}
		<p class="dates" data-testid="dates-not-set">{placeholder}</p>
	{:else}
		<p class="dates">
			{formatRange(item.start, item.end)}
			<span class="muted">· {startLabel(item.start, today)}</span>
		</p>
		<p class="due" class:overdue={item.end < today && !done}>
			{#if done}Done{:else}{dueLabel(item.end, today, item.working_days_left)}{/if}
			{#if item.agreed_date}<span class="client muted">· {clientDateLabel(item.agreed_date)}</span>{/if}
		</p>
	{/if}

	{#if item.can_set_status}
		<!-- A segmented control, not radios: arrow keys must not save. Each button is one explicit save. -->
		<div class="status" role="group" aria-label={`Status of ${title}`}>
			{#each STATUS_OPTIONS.filter((o) => o.value !== 'done' || !hint) as opt (opt.value)}
				<button
					type="button"
					class="seg"
					class:on={status === opt.value}
					aria-pressed={status === opt.value}
					aria-disabled={busy}
					onclick={() => {
						if (busy || status === opt.value) return;
						void onstatus(opt.value);
					}}>{opt.label}</button
				>
			{/each}
		</div>
		{#if hint}<p class="muted small" data-testid="done-hint">{hint}</p>{/if}
		<FormMessage message={error} />
	{:else}
		<p class="muted small">Status: {STATUS_OPTIONS.find((o) => o.value === status)?.label}</p>
	{/if}

	<p class="links">
		<a href={item.links.project}>Open project</a>
		{#if item.links.delivery}<a href={item.links.delivery}>Upload masters</a>{/if}
		{#if item.links.versions}<a href={item.links.versions}>Versions</a>{/if}
	</p>
</article>

<style>
	/* A notice's link lands on this item (#item-{id}). */
	.card:target {
		outline: 2px solid var(--focus, currentColor);
		scroll-margin-top: 5rem;
	}
	.card {
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		padding: var(--space-3);
		overflow-wrap: anywhere;
	}
	.card.done {
		opacity: 0.7;
	}
	.card.done h3 {
		text-decoration: line-through;
		text-decoration-thickness: 1px;
	}
	header {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-size: 0.85rem;
	}
	.swatch {
		width: 0.75rem;
		height: 0.75rem;
		border-radius: 3px;
		flex: none;
	}
	.code {
		font-weight: 600;
	}
	h3 {
		margin: var(--space-1) 0 0;
		font-size: 1.05rem;
	}
	p {
		margin: var(--space-1) 0 0;
	}
	.of,
	.small {
		font-size: 0.85rem;
	}
	.due.overdue {
		color: var(--danger);
		font-weight: 600;
	}
	.status {
		margin: var(--space-3) 0 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.seg {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-height: 44px;
		min-width: 44px;
		padding: 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-1);
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.seg.on {
		border-color: var(--accent);
		background: color-mix(in srgb, var(--accent) 18%, transparent);
		font-weight: 600;
	}
	.seg[aria-disabled='true'] {
		cursor: progress;
	}
	.seg:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	.links {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin-top: var(--space-3);
	}
	.links a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
</style>
