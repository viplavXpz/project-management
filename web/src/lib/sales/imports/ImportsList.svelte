<script lang="ts">
	/** The imports so far, newest first: folded until opened (the owner, 27 Dec 2026), under the
	 *  calling order of the lists. */
	import { dayAt } from '$lib/format';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { addedNobody, n } from './counts';
	import type { ImportView } from './types';

	let { imports }: { imports: ImportView[] } = $props();
	let folded = $state(true);

	const day = (iso: string) => dayAt(iso);

	function detail(i: ImportView): string {
		const bits = [i.source === 'apollo' ? 'Apollo' : (i.file_name ?? 'File'), day(i.created_at)];
		// Nothing added: the status says so and the import's own page says why. The reason here ran
		// five lines tall in the narrow middle column (UI audit 23 Dec).
		if (!addedNobody(i)) bits.push(`${n(i.created)} added`);
		if (i.review_open) bits.push(`${n(i.review_open)} to review`);
		return bits.join(', ');
	}
</script>

<List label="Past imports" count={imports.length} foldable bind:folded testid="imports-list">
	{#each imports as i (i.id)}
		<ListRow name={i.list_name ?? 'Import'} statusWidth="13rem" href={`/sales/imports/${i.id}`} detail={detail(i)} action={{ label: 'Open', name: `Open ${i.list_name ?? 'import'}`, href: `/sales/imports/${i.id}` }} testid="import-row">
			{#snippet status()}
				{#if i.state === 'running'}<Status kind="in_progress" text={`${n(i.done)} of ${n(i.total)}`} />
				{:else if i.state === 'done' && i.created === 0}<Status kind="at_risk" text="Finished, nothing added" />
				{:else if i.state === 'done'}<Status kind="done" text="Finished" />
				{:else if i.state === 'undone'}<Status kind="neutral" text="Undone" />
				{:else}<Status kind="late" text="Not finished" />{/if}
			{/snippet}
		</ListRow>
	{/each}
	{#snippet empty()}<EmptyState line="No imports yet." />{/snippet}
</List>
