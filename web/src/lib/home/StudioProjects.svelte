<!-- The artists' list of projects (a Lead Artist has them on the home): a line each, and one box to find one. -->
<script lang="ts">
	import { rowDay } from '$lib/format';
	import type { StudioProjects } from '$lib/server/studio-projects';
	import { healthText, matches } from '$lib/studio/things';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';

	let { data, base = '/projects' }: { data: StudioProjects; base?: string } = $props();

	let query = $state('');
	const shown = $derived(data.projects.filter((p) => matches(query, p.name, p.client_company_name)));
</script>

<PageHeader title="Projects">
	{#snippet side()}
		<input class="input find" type="search" aria-label="Find a project" placeholder="Find a project" autocomplete="off" bind:value={query} />
	{/snippet}
</PageHeader>

<List label="Projects" hideLabel count={shown.length}>
	{#snippet empty()}
		<EmptyState
			line={query.trim() ? `No project matches “${query.trim()}”.` : 'No projects yet.'}
			action={query.trim() ? { label: 'Clear', onclick: () => (query = '') } : undefined}
		/>
	{/snippet}
	{#each shown as p (p.id)}
		<ListRow
			name={p.name}
			href="/projects/{p.id}"
			detail={p.client_company_name}
			date={p.delivery_date ? rowDay(p.delivery_date) : 'No date yet'}
			testid="project-row"
		>
			{#snippet status()}
				{#if p.archived}<Status kind="neutral" text="Archived" />
				{:else if p.stage === 'delivered'}<Status kind="done" text="Delivered" />
				{:else if p.health !== 'on_track'}<Status kind={p.health} text={healthText(p.health, p.health_reason)} />{/if}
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
