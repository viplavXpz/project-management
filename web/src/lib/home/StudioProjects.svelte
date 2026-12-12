<!-- The list of projects (the sidebar's Projects): a line each under a heading row (Project, Company, Next, Delivery, State), and one box to narrow it. -->
<script lang="ts">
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
	const shown = $derived(data.projects.filter((p) => matches(query, p.name, p.client_company_name)));
	/** "Layout review, Thu 14 Mar": the next date of a running project, when the home knows it. */
	const nextOf = (id: string) => {
		const n = data.next[id];
		return n ? `${n.name}, ${rowDay(n.due_on, data.today)}` : '';
	};
</script>

<PageHeader title="Projects" meta={`${shown.length} ${shown.length === 1 ? 'project' : 'projects'}`}>
	{#snippet side()}
		<input class="input find" type="search" aria-label="Find a project" placeholder="Find a project" autocomplete="off" bind:value={query} />
	{/snippet}
</PageHeader>

<List
	label="Projects"
	hideLabel
	count={shown.length}
	columns={{ name: 'Project', detail: 'Company', next: 'Next', date: 'Delivery', status: 'State' }}
	filtered={query.trim() ? { note: `Showing ${shown.length} of ${data.projects.length}`, onclear: () => (query = '') } : undefined}
>
	{#snippet empty()}
		<EmptyState line={query.trim() ? `No project matches “${query.trim()}”.` : 'No projects yet.'} />
	{/snippet}
	{#each shown as p (p.id)}
		<ListRow
			name={p.name}
			href="/projects/{p.id}"
			detail={p.client_company_name}
			next={nextOf(p.id)}
			date={p.delivery_date ? rowDay(p.delivery_date, data.today) : 'No date yet'}
			testid="project-row"
		>
			{#snippet status()}
				{#if p.archived}<Status kind="neutral" text="Archived" />
				{:else if p.stage === 'delivered'}<Status kind="done" text="Delivered" />
				{:else if p.health !== 'on_track'}<Status kind={p.health} text={p.health === 'late' ? 'Late' : 'At risk'} />{/if}
			{/snippet}
		</ListRow>
	{/each}
</List>
<p><a class="switch btn quiet small" href={data.archived ? base : `${base}?archived=1`}>{data.archived ? 'Hide archived projects' : 'Show archived projects too'}</a></p>

<style>
	.find {
		width: 200px;
	}
	.switch {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
	}
</style>
