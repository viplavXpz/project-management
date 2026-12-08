<script lang="ts">
	/** The other people at the company (the person page's Company tab, and the company page). */
	import { goto } from '$app/navigation';
	import Status from '$lib/ui/Status.svelte';
	import PersonForm from './PersonForm.svelte';
	import type { Colleague } from './types';

	let { people, companyId, companyName }: {
		people: Colleague[];
		companyId: string;
		companyName: string;
	} = $props();

	let adding = $state(false);
</script>

<div class="people" data-testid="company-people">
	{#if people.length === 0}
		<p class="empty">Nobody else at {companyName} yet.</p>
	{:else}
		<ul>
			{#each people as p (p.id)}
				<li>
					<a class="name" href="/sales/people/{p.id}">{p.name}</a>
					<span class="job">{p.job_title ?? ''}</span>
					<Status kind="neutral" text={p.status} />
				</li>
			{/each}
		</ul>
	{/if}
	<button type="button" class="btn quiet" onclick={() => (adding = true)} data-testid="add-colleague">Add someone at {companyName}</button>
</div>

<PersonForm bind:open={adding} {companyId} {companyName} onsaved={(id) => goto(`/sales/people/${id}`)} />

<style>
	.people {
		display: grid;
		gap: var(--space-4);
	}
	.empty {
		margin: 0;
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
		gap: var(--space-3);
		align-items: center;
		min-height: var(--row-dense);
		border-bottom: 1px solid var(--border);
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
	}
	.job {
		color: var(--text-2);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		.job {
			grid-column: 1 / -1;
		}
	}
</style>
