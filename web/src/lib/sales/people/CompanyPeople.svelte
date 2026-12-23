<script lang="ts">
	/** The people at the company (the person page's Company tab, and the company page): the caller's
	 *  own in full, then, by name only, the people other reps work with. */
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import LeadStatus from './table/LeadStatus.svelte';
	import { colleagueStatus } from './colleague-status';
	import { loadStatuses } from './statuses';
	import PersonForm from './PersonForm.svelte';
	import { istToday, rowDay } from '$lib/format';
	import { isLate } from './table/columns';
	import { withRep } from '$lib/companies/company';
	import type { Colleague } from './types';

	/** The server may also say when each person is next to be called (`follow_up_on`), who owns them
	 *  (`owner_name`; null: nobody), their lane and whether they are parked; each is shown when sent. */
	type Person = Colleague & { follow_up_on?: string | null; owner_name?: string | null; lane?: string; parked?: boolean };

	let { people, alsoHere = [], companyId, companyName }: {
		people: Person[];
		/** The other reps' people: name, job title and their rep. Not clickable. */
		alsoHere?: { name: string; job_title?: string | null; rep_name?: string | null }[];
		companyId: string;
		companyName: string;
	} = $props();

	let adding = $state(false);
	const anyDate = $derived(people.some((p) => !!p.follow_up_on));
	const showOwner = $derived(people.some((p) => p.owner_name !== undefined));
	const today = istToday();
	const lateOf = (p: Person) => isLate({ follow_up_on: p.follow_up_on ?? null, lane: p.lane ?? '' } as Parameters<typeof isLate>[0], today);

	// A status is shown by its name (the server's, else the studio's list); never the key.
	let labels = $state(new Map<string, string>());
	onMount(() => {
		void loadStatuses()
			.then((r) => (labels = new Map(r.statuses.map((s) => [s.code, s.label]))))
			.catch(() => {});
	});
</script>

<div class="people" data-testid="company-people">
	<List label="Leads" count={people.length} columns={showOwner ? { name: 'Lead', detail: 'Job title', next: 'Rep', date: anyDate ? 'Next action' : undefined, status: 'Status', statusWidth: '15rem' } : undefined}>
		{#snippet side()}<button type="button" class="btn quiet small" onclick={() => (adding = true)} data-testid="add-colleague" aria-label="Add lead at {companyName}">Add lead</button>{/snippet}
		{#snippet empty()}<EmptyState line="Nobody else at {companyName} yet." />{/snippet}
		{#each people as p (p.id)}
			<ListRow name={p.name} href="/sales/people/{p.id}" statusWidth="15rem" detail={p.job_title ?? ''} next={showOwner ? (p.owner_name ?? 'Nobody') : undefined} date={anyDate ? (p.follow_up_on ? `Next action ${rowDay(p.follow_up_on)}` : '') : undefined} testid="colleague-row">
				{#snippet status()}
					{#if p.parked}<Status kind="neutral" text="Parked{colleagueStatus(p, labels) ? `: ${colleagueStatus(p, labels)}` : ''}" />
					{:else if colleagueStatus(p, labels) || lateOf(p)}<LeadStatus label={colleagueStatus(p, labels)} late={lateOf(p)} />{/if}
				{/snippet}
			</ListRow>
		{/each}
	</List>
	{#if alsoHere.length > 0}
		<List label="Also at this company" count={alsoHere.length}>
			{#each alsoHere as p, i (i)}
				<ListRow name={p.name} detail={p.job_title ?? ''} next={withRep(p.rep_name)} testid="also-here-row" />
			{/each}
		</List>
	{/if}
</div>

<PersonForm bind:open={adding} {companyId} {companyName} onsaved={(id) => { toast('Lead added'); void goto(`/sales/people/${id}`); }} />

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
