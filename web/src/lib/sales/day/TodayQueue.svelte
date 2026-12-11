<script lang="ts">
	/**
	 * Today as one queue in call order (sales redesign, Part 3): Late and due, Call back at a set
	 * time, Try again, Fresh. A heading shows only where there is somebody. Each row (UI review
	 * finding 2): a follow-up says its company, "try 2 of 5" and the last note; a fresh lead its job
	 * title, company and their time when it differs from the rep's (`rowDetail`); the date column
	 * says how late (never "new"); the status pill is left out for a lead nobody has called (the
	 * Fresh heading says it). A Call button per row (it opens the lead and dials; round 44 px on a
	 * phone, where a row is two short lines). Pressing the row opens the lead. "Done today" (folded) lists who was called and what was set. Every link
	 * opens the lead in the calling layout (`?queue=today`, spec Part 4).
	 */
	import { formatInstant } from '$lib/format';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { queueHref } from './calling-queue';
	import { callHref, doneLine, queueSections, rowDate, rowDetail } from './today';
	import type { DoneItem, TodayItem, TodaySection } from './types';

	let { sections, zone, done = [], readonly = false }: {
		sections: TodaySection[];
		/** The rep's time zone, to show another time only when it differs from the rep's clock. */
		zone: string;
		done?: DoneItem[];
		readonly?: boolean;
	} = $props();

	const queue = $derived(queueSections(sections));
	let folded = $state(true);

	/** The default status of a lead nobody has called says nothing the Fresh heading does not. */
	const pill = (i: TodayItem) => (i.status === 'UNKNOWN' ? '' : i.status_label);
</script>

<div class="today" data-testid="today-list">
	{#each queue as s (s.key)}
		<List label={s.heading} count={s.total} note={s.more > 0 ? `first ${s.items.length} shown` : undefined} testid="today-{s.key}">
			{#each s.items as i (i.person_id)}
				<ListRow
					name={i.name}
					href={readonly ? undefined : queueHref(i.person_id)}
					detail={rowDetail(i, zone)}
					date={rowDate(i.reason)}
					compact
					action={readonly ? null : { label: 'Call', name: `Call ${i.name}`, href: callHref(i.person_id), testid: 'row-call' }}
					testid={i.inside_hours ? 'today-row' : 'today-row-outside'}
				>
					{#snippet status()}{#if pill(i)}<Status kind="neutral" text={pill(i)} />{/if}{/snippet}
				</ListRow>
			{/each}
		</List>
	{:else}
		<p class="none" data-testid="today-empty">Nobody is waiting. New leads arrive here as they are given to you.</p>
	{/each}

	{#if done.length > 0}
		<List label="Done today" count={done.length} foldable bind:folded testid="today-done">
			{#each done as d (d.person_id + d.at)}
				<ListRow
					name={d.name}
					href={readonly ? undefined : queueHref(d.person_id)}
					detail={[d.company_name, doneLine(d)].filter(Boolean).join(' · ')}
					date={formatInstant(d.at)}
					testid="done-row"
				/>
			{/each}
		</List>
	{/if}
</div>

<style>
	.today :global([data-testid='today-row-outside'] .name),
	.today :global([data-testid='today-row-outside'] .detail) {
		color: var(--text-2);
	}
	.none {
		margin: 0 0 var(--space-6);
		color: var(--text-2);
	}
</style>
