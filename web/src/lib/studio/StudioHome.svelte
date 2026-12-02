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
	<div class="group">
		<Things label="Needs you" rows={needs} today={home.today} main waiting={home.waiting} readOnly={data.previewing} testid="needs-you" />
	</div>
{/if}

{#if waiting.length > 0}
	<section class="group" id="waiting" aria-labelledby="waiting-h">
		<h2 id="waiting-h">Waiting on clients <span class="num">{waiting.length}</span></h2>
		<Things label="Waiting on clients" rows={waiting} today={home.today} waiting={home.waiting} readOnly={data.previewing} testid="waiting" />
	</section>
{/if}

{#if running.length > 0 || query.trim() === ''}
	<div id="running">
		<List label="Running" count={running.length} testid="running">
			{#snippet empty()}
				<EmptyState line="No projects yet." action={data.canCreate ? { label: 'New project', href: '/projects/new' } : undefined} />
			{/snippet}
			{#each running as r (r.project_id)}
				<li class="run" data-testid="running-row">
					<div class="name">
						<a href="/projects/{r.project_id}">{r.name}</a>
						<span>{r.client_company_name}</span>
					</div>
					<div class="why" data-testid="health">
						{#if r.stage === 'delivered'}
							<Status kind="done" text="Delivered" />
						{:else if r.health !== 'on_track'}
							<Status kind={r.health} text={healthText(r.health, r.health_reason, home.today)} />
						{/if}
					</div>
					<div class="next num">{next(r)}</div>
				</li>
			{/each}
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
	<a href={data.showArchived ? '/' : '/?archived=1'} data-sveltekit-reset="false">{data.showArchived ? 'Hide archived projects' : 'Show archived projects'}</a>
</p>

<style>
	.find {
		width: 200px;
	}
	.group {
		margin: 0 0 var(--space-6);
	}
	.group:not(section) {
		border-top: 1px solid var(--border);
	}
	h2 {
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: var(--space-6);
		margin: 0;
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	.run {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr) minmax(0, 16rem);
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.run:hover {
		background: var(--surface-1);
	}
	.name {
		display: grid;
		min-width: 0;
		hyphens: auto;
		overflow-wrap: anywhere;
		color: var(--text-2);
	}
	.name a {
		font: var(--t-strong);
		text-decoration: none;
	}
	.name a::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.name a:focus-visible {
		outline: none;
	}
	.name a:focus-visible::after {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.next {
		color: var(--text-2);
		text-align: right;
		overflow-wrap: break-word;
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
		/* The name on its own line, however long; then why, then the next date. */
		.run {
			grid-template-columns: minmax(0, 1fr);
		}
		.next {
			text-align: left;
		}
	}
</style>
