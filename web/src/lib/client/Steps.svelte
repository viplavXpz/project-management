<script lang="ts">
	/**
	 * The one timeline of the project: a row per step with its date, its state and, when there is
	 * one, the version to open. A recorded approval says how and by whom it was added, and never
	 * reads as the client's own act.
	 */
	import { rowDay } from '$lib/format';
	import type { ClientProgress } from '$lib/home/types';
	import type { ClientProject } from '$lib/project/types';
	import Status from '$lib/ui/Status.svelte';
	import type { ReviewStateClient } from './types';
	import { approvalLine, askWhom, dateTag, stepStatus, type Timeline } from './words';

	let { id, progress, project, review }: {
		id: string;
		progress: ClientProgress;
		project: ClientProject;
		review: ReviewStateClient | null;
	} = $props();

	const today = $derived(progress.today);
	const isLate = (r: Timeline) =>
		!!project.late && project.late.milestone_name === r.name && project.late.agreed_date === r.due_on;
	const reviewOf = (r: Timeline) => review?.milestones.find((m) => m.milestone_id === r.milestone_id);
	const needOf = (r: Timeline) => progress.needs_you.find((n) => n.kind === 'review' && n.version_id === r.version?.version_id);
	const asks = $derived(askWhom(progress.contact));
	/** A date the studio asks to change waits for the person's yes. */
	const askedAbout = (r: Timeline) => progress.needs_you.some((n) => n.kind === 'decide_date_change' && n.milestone_name === r.name);
</script>

<!-- svelte-ignore a11y_no_redundant_roles -->
<ol role="list" aria-labelledby="steps-h">
	{#each progress.timeline as r (r.milestone_id)}
		{@const late = isLate(r)}
		{@const s = stepStatus(r, { late, need: needOf(r), asks, delivered: !!progress.files_ready })}
		{@const m = reviewOf(r)}
		<li data-testid="step" data-state={r.state}>
			<div class="what">
				<span class="name">{r.name}</span>
				{#if r.version}
					<a href="/projects/{id}/versions/{r.version.version_id}" aria-label="{r.name}, {r.version.client_number ? `Version ${r.version.client_number}` : 'new version'}"
						>{r.version.client_number ? `Version ${r.version.client_number}` : 'New version'}</a
					>
				{/if}
				{#if m?.state === 'approved' && m.approved_how}
					<span class="how" data-testid="approved-how">{approvalLine(m.approved_how, m.approved_on, today)}</span>
					{#if m.approved_how.how === 'recorded' && m.approved_how.note}<span class="how">“{m.approved_how.note}”</span>{/if}
				{/if}
			</div>
			<span class="date num">
				{#if r.due_on}
					{late ? 'Was ' : ''}{rowDay(r.due_on, today)}
					{#if dateTag(r, askedAbout(r))}{@const t = dateTag(r, askedAbout(r))!}<small class="tag" data-testid="date-tag"><Status kind={t.kind} text={t.text} /></small>{/if}
				{:else}
					<span class="unset">Date to be set</span>
				{/if}
			</span>
			<span class="state"><Status kind={s.kind} text={s.text} /></span>
		</li>
	{/each}
</ol>

<style>
	ol {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1.6fr) minmax(0, 0.8fr) minmax(0, 1fr);
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.what {
		display: grid;
		justify-items: start;
		min-width: 0;
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
		max-width: 100%;
		hyphens: auto;
	}
	.what a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		margin-block: calc(-1 * var(--space-2));
	}
	.how {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
		white-space: pre-line;
		max-width: 100%;
	}
	.date {
		color: var(--text);
	}
	.unset {
		color: var(--text-2);
	}
	small {
		display: block;
		margin-top: var(--space-1);
		font: var(--t-label);
		font-weight: 400;
	}
	/* The version's name is a link: it reads as one. */
	.what a {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr) auto;
			grid-template-areas: 'what date' 'state state';
			align-items: start;
			padding: var(--space-3) 0;
			gap: var(--space-1) var(--space-3);
		}
		.what {
			grid-area: what;
		}
		.date {
			grid-area: date;
			max-width: 9.5rem;
			text-align: end;
		}
		.state {
			grid-area: state;
		}
	}
</style>
