<script lang="ts">
	/**
	 * Today's four boxed sections with their counts (design §7.1). Each row: the person and their
	 * company, their status, why they are here, and their own clock. People outside their working
	 * hours come last in a section and are shown greyed with "outside working hours".
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { TodaySection } from './types';

	let { sections, readonly = false }: { sections: TodaySection[]; readonly?: boolean } = $props();

	const EMPTY: Record<string, string> = {
		due: 'No follow-ups due.',
		timed: 'No call-backs at a set time today.',
		retry: 'Nobody to try again today.',
		fresh: 'No fresh leads yet.'
	};

	function detail(company: string | null, time: string, inside: boolean): string {
		const clock = inside ? `their time ${time}` : `their time ${time}, outside working hours`;
		return company ? `${company} · ${clock}` : clock;
	}
</script>

<div class="today" data-testid="today-list">
	{#each sections as s (s.key)}
		{@const hidden = s.total - s.items.length}
		<List label={s.label} count={s.total} note={hidden > 0 ? `first ${s.items.length} shown` : undefined} testid="today-{s.key}">
			{#snippet empty()}<EmptyState line={EMPTY[s.key] ?? 'Nobody here.'} />{/snippet}
			{#each s.items as i (i.person_id)}
				<ListRow
					name={i.name}
					href={readonly ? undefined : `/sales/people/${i.person_id}`}
					detail={detail(i.company_name ?? null, i.local_time, i.inside_hours)}
					date={i.reason}
					testid={i.inside_hours ? 'today-row' : 'today-row-outside'}
				>
					{#snippet status()}<Status kind="neutral" text={i.status} />{/snippet}
				</ListRow>
			{/each}
		</List>
	{/each}
</div>

<style>
	.today :global([data-testid='today-row-outside'] .name),
	.today :global([data-testid='today-row-outside'] .detail) {
		color: var(--text-2);
	}
</style>
