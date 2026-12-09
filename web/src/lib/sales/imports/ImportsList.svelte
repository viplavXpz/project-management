<script lang="ts">
	/** The imports so far, newest first. */
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { n } from './counts';
	import type { ImportView } from './types';

	let { imports }: { imports: ImportView[] } = $props();

	const day = (iso: string) =>
		new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });

	function detail(i: ImportView): string {
		const bits = [i.source === 'apollo' ? 'Apollo' : (i.file_name ?? 'File'), day(i.created_at)];
		bits.push(`${n(i.created)} added`);
		if (i.review_open) bits.push(`${n(i.review_open)} to review`);
		return bits.join(', ');
	}
</script>

<List label="Imports" count={imports.length} testid="imports-list">
	{#each imports as i (i.id)}
		<ListRow name={i.list_name ?? 'Import'} href={`/sales/imports/${i.id}`} detail={detail(i)} testid="import-row">
			{#snippet status()}
				{#if i.state === 'running'}<Status kind="in_progress" text={`${n(i.done)} of ${n(i.total)}`} />
				{:else if i.state === 'done'}<Status kind="done" text="Finished" />
				{:else if i.state === 'undone'}<Status kind="neutral" text="Undone" />
				{:else}<Status kind="late" text="Not finished" />{/if}
			{/snippet}
		</ListRow>
	{/each}
	{#snippet empty()}<EmptyState line="No imports yet." />{/snippet}
</List>
