<script lang="ts">
	/** The other people at the company (the person page's Company tab, and the company page). */
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { loadStatuses } from './statuses';
	import PersonForm from './PersonForm.svelte';
	import type { Colleague } from './types';

	let { people, companyId, companyName }: {
		people: Colleague[];
		companyId: string;
		companyName: string;
	} = $props();

	let adding = $state(false);

	// A status is shown by its name; the code stands in until the names have come.
	let labels = $state(new Map<string, string>());
	onMount(() => {
		void loadStatuses()
			.then((r) => (labels = new Map(r.statuses.map((s) => [s.code, s.label]))))
			.catch(() => {});
	});
</script>

<div class="people" data-testid="company-people">
	<List label="People" count={people.length}>
		{#snippet empty()}<EmptyState line="Nobody else at {companyName} yet." />{/snippet}
		{#each people as p (p.id)}
			<ListRow name={p.name} href="/sales/people/{p.id}" detail={p.job_title ?? ''} testid="colleague-row">
				{#snippet status()}<Status kind="neutral" text={labels.get(p.status) ?? p.status} />{/snippet}
			</ListRow>
		{/each}
	</List>
	<button type="button" class="btn quiet" onclick={() => (adding = true)} data-testid="add-colleague">Add someone at {companyName}</button>
</div>

<PersonForm bind:open={adding} {companyId} {companyName} onsaved={(id) => goto(`/sales/people/${id}`)} />

<style>
	.people {
		display: grid;
		gap: var(--space-3);
		justify-items: start;
	}
	.people > :global(.group) {
		justify-self: stretch;
		margin-bottom: 0;
	}
</style>
