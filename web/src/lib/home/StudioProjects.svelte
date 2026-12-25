<!-- The list of projects (the sidebar's Projects): a line each under a heading row (Project, Company, Next, Delivery, State), and one box to narrow it. -->
<script lang="ts">
	import { page } from '$app/state';
	import { rowDay } from '$lib/format';
	import type { StudioProjects } from '$lib/server/studio-projects';
	import { matches } from '$lib/studio/things';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';

	let { data, base = '/projects' }: { data: StudioProjects; base?: string } = $props();

	let query = $state('');
	let only = $state<'all' | 'trouble'>('all');
	// Late first, then at risk, then the rest, each in the order the server gave.
	const rank = (p: StudioProjects['projects'][number]) => (p.archived || p.stage === 'delivered' ? 3 : p.health === 'late' ? 0 : p.health === 'at_risk' ? 1 : 2);
	const trouble = (p: StudioProjects['projects'][number]) => !p.archived && p.stage !== 'delivered' && p.health !== 'on_track';
	const ordered = $derived(data.projects.map((p, i) => ({ p, i })).sort((a, b) => rank(a.p) - rank(b.p) || a.i - b.i).map((x) => x.p));
	const troubleCount = $derived(ordered.filter(trouble).length);
	const shown = $derived(ordered.filter((p) => (only === 'all' || trouble(p)) && matches(query, p.name, p.client_company_name)));
	/** A name that two projects share gets a second line (when it was started) so they can be told apart. */
	const twins = $derived.by(() => {
		const seen = new Map<string, number>();
		for (const p of data.projects) seen.set(p.name.trim().toLowerCase(), (seen.get(p.name.trim().toLowerCase()) ?? 0) + 1);
		return seen;
	});
	const nameOf = (p: StudioProjects['projects'][number]) =>
		(twins.get(p.name.trim().toLowerCase()) ?? 0) > 1 ? `${p.name} (started ${rowDay(p.created_on, data.today)})` : p.name;
	/** "Layout review, Thu 14 Mar": the next date of a running project, when the home knows it; else a grey "None planned". */
	const nextOf = (id: string) => {
		const n = data.next[id];
		return n ? `${n.name}, ${rowDay(n.due_on, data.today)}` : 'None planned';
	};
	const stateOf = (p: StudioProjects['projects'][number]) => (p.archived ? 'Archived' : p.stage === 'delivered' ? 'Delivered' : p.on_hold ? 'On hold' : p.health !== 'on_track' ? 'trouble' : '');
	// The State column is not drawn when no row has anything to say (a freelancer's two quiet projects).
	const anyState = $derived(shown.some((p) => stateOf(p) !== ''));
	const freelancer = $derived(!!page.data.me && page.data.me.side === 'studio' && !page.data.me.studio_caps.includes('project.view'));
	/** UX 10.10: a new project starts here too, not only on Home. */
	const canCreate = $derived(!!page.data.me?.studio_caps.includes('project.create') && !page.data.me?.preview_of);
</script>

<PageHeader title="Projects" meta={`${shown.length} ${shown.length === 1 ? 'project' : 'projects'}`}>
	{#snippet side()}
		{#if canCreate}<a class="btn" href="/projects/new" data-testid="projects-new">New project</a>{/if}
	{/snippet}
</PageHeader>

<!-- One filter row (review 4.2): the search first, then the quick switches. -->
<div class="chips" role="group" aria-label="Which projects">
	<input class="input find" type="search" aria-label="Find a project" placeholder="Find a project" autocomplete="off" bind:value={query} />
	<button type="button" class="btn quiet small choice" aria-pressed={only === 'all'} onclick={() => (only = 'all')}>All</button>
	<button type="button" class="btn quiet small choice" aria-pressed={only === 'trouble'} onclick={() => (only = 'trouble')}>Late or at risk{troubleCount > 0 ? ` (${troubleCount})` : ''}</button>
	{#if freelancer}<a class="mine" href="/my-work">Your tasks are in My work</a>{/if}
</div>

<List
	label="Projects"
	hideLabel
	count={shown.length}
	columns={{ name: 'Project', detail: 'Company', next: 'Next', date: 'Delivery', ...(anyState ? { status: 'State' } : {}) }}
	filtered={query.trim() || only === 'trouble'
		? { note: `Showing ${shown.length} of ${data.projects.length}`, onclear: () => ((query = ''), (only = 'all')) }
		: undefined}
>
	{#snippet empty()}
		<EmptyState line={query.trim() ? `No project matches “${query.trim()}”.` : only === 'trouble' ? 'Nothing is late or at risk.' : 'No projects yet.'} />
	{/snippet}
	{#each shown as p (p.id)}
		<!-- On a phone the next date says what it is ("Next: "), and is left out when it is the delivery
		     itself, which the line under it already gives (round 3, 19). -->
		{#snippet nextCell()}{@const n = nextOf(p.id)}<span class="next" class:same={!!p.delivery_date && data.next[p.id]?.due_on === p.delivery_date}><span class="phone-label">{'Next: '}</span><span class:none={!data.next[p.id]}>{n}</span></span>{/snippet}
		{#snippet stateCell()}
			{#if p.archived}<Status kind="neutral" text="Archived" />
			{:else if p.stage === 'delivered'}<Status kind="done" text="Delivered" />
			{:else if p.on_hold}<Status kind="on_hold" text="On hold" />
			{:else if p.health !== 'on_track'}<Status kind={p.health} text={p.health === 'late' ? 'Late' : 'At risk'} />{/if}
		{/snippet}
		{#snippet dateCell()}<span class="phone-label">{'Delivery '}</span><span class:none={!p.delivery_date}>{p.delivery_date ? rowDay(p.delivery_date, data.today) : 'No date yet'}</span>{/snippet}
		<ListRow
			name={nameOf(p)}
			href="/projects/{p.id}"
			detail={p.client_company_name}
			next={nextCell}
			date={dateCell}
			status={anyState ? stateCell : undefined}
			testid="project-row"
		/>
	{/each}
</List>
<p><a class="switch" href={data.archived ? base : `${base}?archived=1`}>{data.archived ? 'Hide archived projects' : 'Show archived projects too'}</a></p>

<style>
	.find {
		width: 200px;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0 0 var(--space-3);
	}
	.mine {
		display: inline-flex;
		align-items: center;
		min-height: 24px;
		margin-left: var(--space-2);
		color: var(--text-2);
		text-decoration: underline;
	}
	.switch {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
		text-decoration: underline;
	}
	/* Rows open: the name shows it on hover and focus. */
	:global([data-testid='project-row']:is(:hover, :focus-within) .name a) {
		text-decoration: underline;
	}
	/* A date with nothing behind it is grey, never a blank cell. */
	.none {
		color: var(--text-2);
	}
	.phone-label {
		display: none;
	}
	@media (max-width: 767px) {
		/* On a phone the date has no column heading: it says what it is. */
		.phone-label {
			display: inline;
		}
		.next.same {
			display: none;
		}
	}
</style>
