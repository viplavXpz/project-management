<script lang="ts">
	/**
	 * One piece of the person's own work as a row of a `List`: its name (the link to the project) and
	 * the project, the dates with how much time is left, the client date, "Moved from ..." when a
	 * date moved, a visible Start button and the status as a dropdown when allowed; where the status
	 * is set by something else (the files delivered, the client's approval) it says so and offers that action.
	 * Finished work stays in place, folded to its title, until the page is left.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { projectColour } from '$lib/schedule/colour';
	import { formatDayWithWeekday, formatRange } from '$lib/schedule/dates';
	import {
		clientDateLabel,
		doneHint,
		dueLabel,
		laterStartLine,
		lateStartLabel,
		pastAccessLine,
		placeholderLabel,
		STATUS_OPTIONS,
		urgency,
		whyNotSettable,
		type WorkStatusValue
	} from './labels';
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
		accessEndsOn = null,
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
		/** A freelancer's last day: a job ending after it says so. */
		accessEndsOn?: string | null;
		/** Resolves to whether the change was saved. */
		onstatus: (status: WorkStatusValue) => Promise<boolean>;
	} = $props();

	const colour = $derived(projectColour(item.project.id));
	const done = $derived(status === 'done');
	const placeholder = $derived(placeholderLabel(item));
	const hint = $derived(doneHint(item));
	const kinds = $derived(STATUS_OPTIONS.filter((o) => o.value !== 'done' || !hint).map((o) => o.value as StatusKind));
	// A row that cannot be set here carries its one real action as a visible button.
	const next = $derived(
		item.links.delivery
			? { label: 'Add final files', href: item.links.delivery }
			: item.links.versions
				? { label: 'Versions', href: item.links.versions }
				: null
	);
	const why = $derived(item.can_set_status || done ? null : whyNotSettable(item.milestone.kind));
	const later = $derived(laterStartLine(item.start, today, item.working_days_left));
	const lateStart = $derived(lateStartLabel(item, status, today));
	const tone = $derived(done || item.with_client_since ? 'plain' : urgency(item.end, today, item.working_days_left));
	const pastAccess = $derived(pastAccessLine(item.end, accessEndsOn, done));
</script>

<li class="row" class:done>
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
				<p class="num">{formatRange(item.start, item.end)}</p>
				<p class="due" class:overdue={tone === 'late' && !item.with_client_since} class:soon={tone === 'soon'}>
					{#if done}Done{:else if item.with_client_since}<span data-testid="with-client">With the client since {formatDayWithWeekday(item.with_client_since)}</span>{:else if later}{later}{:else}{dueLabel(item.end, today, item.working_days_left)}{/if}
					{#if item.agreed_date}<span class="muted">{` · ${clientDateLabel(item.agreed_date)}`}</span>{/if}
				</p>
				{#if lateStart}<p class="soon-note" data-testid="late-start">{lateStart}</p>{/if}
				{#if pastAccess}<p class="past-access" data-testid="past-access">{pastAccess}</p>{/if}
				{#if moved}<p class="moved" data-testid="moved-dates">{moved}</p>{/if}
			{/if}
		</div>
		<div class="act">
			{#if item.can_set_status}
				{#if status === 'not_started'}
					<button type="button" class="btn start" disabled={busy} aria-label={`Start ${item.name}`} onclick={() => void onstatus('in_progress')} data-testid="work-start">Start</button>
				{/if}
				<Status
					kind={status as StatusKind}
					label={`Status of ${item.name}`}
					options={kinds}
					disabled={busy}
					onchange={(k) => void onstatus(k as WorkStatusValue)}
				/>
				{#if hint}<p class="hint" data-testid="done-hint">{hint}</p>{/if}
				<!-- A task whose Done is set by the files or the client still leads to that action. -->
				{#if hint && next}<a class="btn quiet" href={next.href} aria-label={`${next.label}: ${item.name}`} data-testid="work-next">{next.label}</a>{/if}
				<FormMessage message={error} />
			{:else}
				<Status kind={status as StatusKind} />
				{#if why}<p class="hint" data-testid="why-not">{why}</p>{/if}
				{#if next}<a class="btn quiet" href={next.href} aria-label={`${next.label}: ${item.name}`} data-testid="work-next">{next.label}</a>{/if}
			{/if}
		</div>
	</article>
</li>

<style>
	.row {
		list-style: none;
		border-bottom: 1px solid var(--border);
	}
	.in {
		display: grid;
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 11rem);
		gap: var(--space-2) var(--space-5);
		align-items: start;
		padding: var(--space-3) var(--space-4);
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
		text-decoration: underline;
		text-decoration-color: var(--border);
		text-underline-offset: 3px;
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
	.due {
		color: var(--text);
	}
	.due.overdue {
		color: var(--danger);
		font-weight: 600;
	}
	.due.soon,
	.soon-note {
		color: var(--warning);
		font-weight: 600;
	}
	.past-access {
		color: var(--warning);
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
	@media (max-width: 1023px) {
		.in {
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
	}
</style>
