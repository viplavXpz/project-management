<script lang="ts">
	/**
	 * One client fix assigned to the person (Plan 5 D17): the number, the frame or pin, a snapshot
	 * thumbnail, what the client asked for, where it came from ("From the client's call, 2 Dec"
	 * when the studio logged it for them), and a link that opens the review page at that comment.
	 * No client name: it is not needed to make the change.
	 */
	import BoardThumb from '$lib/review/BoardThumb.svelte';
	import { projectColour } from '$lib/schedule/colour';
	import { dueLabel, fixPlaceLabel, fixSourceLabel } from './labels';
	import type { WorkFixData } from './types';

	let { fix, today }: { fix: WorkFixData; today: string } = $props();

	const colour = $derived(projectColour(fix.project.id));
	const place = $derived(fixPlaceLabel(fix));
	const reopened = $derived(fix.status === 'reopened');
	const started = $derived(fix.status === 'in_progress');
</script>

<article class="card" id="item-{fix.comment_id}" data-work-fix={fix.comment_id} aria-label={`${place}, ${fix.project.code}`}>
	<header>
		<span class="swatch" style:background={colour.bg} aria-hidden="true"></span>
		<span class="code">{fix.project.code}</span>
		<span class="project muted">{fix.project.name}</span>
	</header>
	<div class="row">
		<BoardThumb projectId={fix.project.id} commentId={fix.comment_id} hasSnapshot={fix.has_snapshot} alt={place} />
		<div class="text">
			<h3 data-focus-title>{place}</h3>
			<p class="muted of">{fix.milestone_name}{#if reopened} · reopened{:else if started} · started{/if}</p>
		</div>
	</div>
	<p class="body">{fix.body}</p>
	<p class="source muted" data-testid="fix-source">{fixSourceLabel(fix.recorded)}</p>
	{#if fix.is_placeholder}
		<p class="dates" data-testid="dates-not-set">Dates not set yet</p>
	{:else}
		<p class="due" class:overdue={fix.due < today}>{dueLabel(fix.due, today, fix.working_days_left)}</p>
	{/if}
	<p class="links"><a href={fix.link} data-testid="fix-link">Open the frame<span class="sr-only"> for {place}</span></a></p>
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
	.row {
		display: flex;
		gap: var(--space-3);
		align-items: center;
		margin-top: var(--space-2);
	}
	h3 {
		margin: 0;
		font-size: 1.05rem;
	}
	p {
		margin: var(--space-1) 0 0;
	}
	.of,
	.source {
		font-size: 0.85rem;
	}
	.body {
		white-space: pre-wrap;
		display: -webkit-box;
		-webkit-line-clamp: 4;
		line-clamp: 4;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.due.overdue {
		color: var(--danger);
		font-weight: 600;
	}
	.links a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
</style>
