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
					{#if p.job_title}<span class="job">{p.job_title}</span>{/if}
					<span class="status"><Status kind="neutral" text={p.status} /></span>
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
	/* Name, job and status share one row; on a phone the job drops below the name and the status
	   stays beside it, so a status always reads as its own person's (QA I7). */
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
		grid-template-areas: 'name job status';
		gap: var(--space-1) var(--space-3);
		align-items: center;
		min-height: var(--row-dense);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.name {
		grid-area: name;
		min-width: 0;
		overflow-wrap: anywhere;
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
	}
	.job {
		grid-area: job;
		color: var(--text-2);
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.status {
		grid-area: status;
		justify-self: end;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr) auto;
			grid-template-areas: 'name status';
		}
		li:has(.job) {
			grid-template-areas:
				'name status'
				'job job';
		}
	}
</style>
