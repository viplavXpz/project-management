<script lang="ts">
	/**
	 * What a bar is, in words: the read-only details the timeline and the list open on a bar
	 * (S1; S2 turns this into the Change dialog). Every fact the bar shows with colour or shape
	 * is said here as text.
	 */
	import { formatRange, workingDays } from './dates';
	import { agreedSentence, pendingSentence, type BarModel } from './layout';

	let {
		bar,
		weekdays,
		holidays,
		names,
		named = true
	}: {
		bar: BarModel;
		/** Say the bar's name: not in the Change dialog, whose title already has it. */
		named?: boolean;
		weekdays: readonly number[];
		holidays: readonly string[];
		/** People's names by id (empty without people.view_artist_names). */
		names: ReadonlyMap<string, string>;
	} = $props();

	const KIND: Record<string, string> = { internal: 'Milestone', review: 'Review', delivery: 'Delivery' };
	const STATUS: Record<string, string> = {
		not_started: 'Not started',
		in_progress: 'In progress',
		done: 'Done'
	};
	const days = $derived(workingDays(bar.start, bar.end, weekdays, holidays));
	const people = $derived(bar.people.map((id) => names.get(id)).filter((n): n is string => !!n));
</script>

<div class="details">
	{#if named}<p class="title"><strong>{bar.name}</strong></p>{/if}
	<!-- Two lines (UI audit 23 Dec, 69: five loose lines): what it is and where it stands, then when and who. -->
	<p class="muted">
		{bar.kind === 'task' ? `Task of ${bar.milestoneName ?? 'a milestone'}` : KIND[bar.milestoneKind]},
		{bar.projectName} · {STATUS[bar.status]}{bar.datesPlaceholder ? ', dates not set yet (from the template)' : ''}
	</p>
	<p>
		{formatRange(bar.start, bar.end)} ({days} working {days === 1 ? 'day' : 'days'}){#if bar.people.length === 0}{' · '}Unassigned{:else if people.length}{' · '}{people.join(', ')}{/if}
	</p>
	{#if bar.doubleBooked}<p class="warn">Double-booked: overlaps other work of the same person.</p>{/if}
	{#if bar.agreedDate}
		<p>Client date {formatRange(bar.agreedDate, bar.agreedDate)}: {agreedSentence(bar.agreedHow)}</p>
	{/if}
	{#if bar.pendingChange}<p>{pendingSentence(bar.pendingChange)}</p>{/if}
	<p><a href="/projects/{bar.projectId}">Open the project</a></p>
</div>

<style>
	.details {
		max-width: 22rem;
	}
	.details p {
		margin: 0 0 var(--space-1);
	}
	.warn {
		color: var(--danger);
	}
</style>
