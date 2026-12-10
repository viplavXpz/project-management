<script lang="ts">
	/**
	 * Today as one queue in call order (sales redesign, Part 3): Late and due, Call back at a set
	 * time, Try again, Fresh. A heading shows only where there is somebody. Each row: the person,
	 * their company, the status by name, the last note on one line, the tries, their own time when
	 * it differs from the rep's; a Call button per row (it opens the lead and dials). Pressing the
	 * row opens the lead. "Done today" (folded) lists who was called and what was set.
	 */
	import { formatInstant } from '$lib/format';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { callHref, doneLine, lastNoteLine, queueSections, showTheirTime, statusName, triesLine } from './today';
	import type { DoneItem, TodayItem, TodaySection } from './types';

	let { sections, defs, mine, done = [], readonly = false }: {
		sections: TodaySection[];
		/** The studio's statuses, to show each by its name. */
		defs: { code: string; label: string }[];
		/** The rep's own clock now ("11:20 am"), to show another time only when it differs. */
		mine: string;
		done?: DoneItem[];
		readonly?: boolean;
	} = $props();

	const queue = $derived(queueSections(sections));
	let folded = $state(true);

	const name = (i: TodayItem) => i.status_label ?? statusName(defs, i.status);
	function detail(i: TodayItem): string {
		const parts = [
			i.company_name,
			showTheirTime(i.local_time, mine) ? `their time ${i.local_time}${i.inside_hours ? '' : ', outside working hours'}` : '',
			triesLine(i.tries ?? 0, i.tries_max),
			lastNoteLine(i.last_note, 90)
		];
		return parts.filter(Boolean).join(' · ');
	}
</script>

<div class="today" data-testid="today-list">
	{#each queue as s (s.key)}
		<List label={s.heading} count={s.total} note={s.more > 0 ? `first ${s.items.length} shown` : undefined} testid="today-{s.key}">
			{#each s.items as i (i.person_id)}
				<ListRow
					name={i.name}
					href={readonly ? undefined : `/sales/people/${i.person_id}`}
					detail={detail(i)}
					date={i.reason}
					action={readonly ? null : { label: 'Call', name: `Call ${i.name}`, href: callHref(i.person_id), testid: 'row-call' }}
					testid={i.inside_hours ? 'today-row' : 'today-row-outside'}
				>
					{#snippet status()}{#if name(i)}<Status kind="neutral" text={name(i)} />{/if}{/snippet}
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
					href={readonly ? undefined : `/sales/people/${d.person_id}`}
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
