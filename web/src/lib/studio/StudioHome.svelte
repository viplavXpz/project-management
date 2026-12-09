<!--
	The studio home: what needs you, what waits on clients, what runs. One row per thing, with the
	button that does it; projects in trouble say why. "Find a project" narrows all three groups and
	also finds archived projects once they are shown.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { rowDay } from '$lib/format';
	import type { StudioHomeData } from '$lib/server/studio-home';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import Things from './Things.svelte';
	import { healthText, matches, type Running, type Thing } from './things';

	let { data }: { data: StudioHomeData } = $props();

	provideMutator();

	let query = $state('');
	const RUNNING_FOLD = 5;
	let allRunning = $state(false);
	const home = $derived(data.home);
	const found = (t: Thing) =>
		matches(query, t.project_name, t.client_company_name, ...(t.booked ?? []).map((b) => b.project_name));
	const needs = $derived(home.needs_you.filter(found));
	const waiting = $derived(home.waiting.filter(found));
	const running = $derived(home.running.filter((r) => matches(query, r.name, r.client_company_name)));
	const archived = $derived(data.archived.filter((p) => matches(query, p.name, p.client_company_name)));
	const nothingFound = $derived(query.trim() !== '' && needs.length + waiting.length + running.length + archived.length === 0);

	const title = $derived(
		home.needs_you.length === 0 ? 'Nothing needs you' : home.needs_you.length === 1 ? '1 thing needs you' : `${home.needs_you.length} things need you`
	);
	const next = (r: Running) =>
		r.next ? `${r.next.milestone_name}, ${rowDay(r.next.due_on, home.today)}` : r.delivery_date ? `Delivery ${rowDay(r.delivery_date, home.today)}` : 'No date yet';

	// Links of older summaries and emails (`/?filter=waiting`) land on their group.
	onMount(() => {
		const filter = new URL(location.href).searchParams.get('filter');
		if (!filter) return;
		const id = filter === 'waiting' || filter === 'client_overdue' ? 'waiting' : 'running';
		document.getElementById(id)?.scrollIntoView({ block: 'start' });
	});
</script>

<PageHeader {title}>
	{#snippet side()}
		<input class="input find" type="search" aria-label="Find a project" placeholder="Find a project" autocomplete="off" bind:value={query} />
		{#if data.canCreate}<a class="btn quiet" href="/projects/new">New project</a>{/if}
	{/snippet}
</PageHeader>

{#if nothingFound}
	<EmptyState line={`No project matches “${query.trim()}”.`} action={{ label: 'Clear', onclick: () => (query = '') }} />
{/if}

{#if needs.length > 0}
	<List label="Needs you" count={needs.length} testid="needs-you">
		<Things label="Needs you" inList rows={needs} today={home.today} waiting={home.waiting} readOnly={data.previewing} />
	</List>
{/if}

{#if waiting.length > 0}
	<div id="waiting">
		<List label="Waiting on clients" count={waiting.length} note="oldest first" testid="waiting">
			<Things label="Waiting on clients" inList rows={waiting} today={home.today} waiting={home.waiting} readOnly={data.previewing} />
		</List>
	</div>
{/if}

{#if running.length > 0 || query.trim() === ''}
	<div id="running">
		<List label="Running" count={running.length} testid="running">
			{#snippet empty()}
				<EmptyState line="No projects yet." action={data.canCreate ? { label: 'New project', href: '/projects/new' } : undefined} />
			{/snippet}
			{#each (allRunning ? running : running.slice(0, RUNNING_FOLD)) as r (r.project_id)}
				{@const flagged = r.stage !== 'delivered' && r.health !== 'on_track'}
				<!-- The label says how it stands in a word; the reason reads after the client's name. -->
				<ListRow
					name={r.name}
					href="/projects/{r.project_id}"
					detail={flagged ? [r.client_company_name, healthText(r.health, r.health_reason, home.today).replace(/^(Late|At risk)(: )?/, '')].filter(Boolean).join(' · ') : r.client_company_name}
					date={next(r)}
					testid="running-row"
				>
					{#snippet status()}
						<span data-testid="health">
							{#if r.stage === 'delivered'}
								<Status kind="done" text="Delivered" />
							{:else if flagged}
								<Status kind={r.health === 'late' ? 'late' : 'at_risk'} text={r.health === 'late' ? 'Late' : 'At risk'} />
							{/if}
						</span>
					{/snippet}
				</ListRow>
			{/each}
			{#if running.length > RUNNING_FOLD && !allRunning}
				<li class="fold"><button type="button" class="btn text" onclick={() => (allRunning = true)}>Show all {running.length}</button></li>
			{/if}
		</List>
	</div>
{/if}

{#if data.showArchived && (archived.length > 0 || query.trim() === '')}
	<List label="Archived" count={archived.length} testid="archived">
		{#snippet empty()}<EmptyState line="Nothing is archived." />{/snippet}
		{#each archived as p (p.id)}
			<ListRow name={p.name} href="/projects/{p.id}" detail={p.client_company_name} date={p.delivery_date ? rowDay(p.delivery_date, home.today) : ''} testid="archived-row" />
		{/each}
	</List>
{/if}
<p class="switch">
	<a class="btn quiet small" href={data.showArchived ? '/' : '/?archived=1'} data-sveltekit-reset="false">{data.showArchived ? 'Hide archived projects' : 'Show archived projects'}</a>
</p>

<style>
	.find {
		width: 200px;
	}
	.fold {
		display: flex;
		align-items: center;
		min-height: var(--hit);
		padding: 0 var(--space-4);
		border-top: 1px solid var(--border);
	}
	.fold .btn {
		padding: 0;
	}
	/* "Layout review, Thu 14 Mar" is a sentence, not a bare date: it gets the room for one line. */
	@media (min-width: 768px) {
		#running :global(li.row) {
			grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.3fr) minmax(0, 15rem) minmax(0, 6rem);
		}
	}
	.switch a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		.find {
			flex: 1 1 11rem;
		}
	}
</style>
