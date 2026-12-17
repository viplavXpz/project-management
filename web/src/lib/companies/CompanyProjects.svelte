<script lang="ts">
	/**
	 * The company's projects. Whoever may open projects gets a link to each; a rep gets one line
	 * "{name} · {state} · delivery {date}" with no link.
	 */
	import { rowDay } from '$lib/format';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { projectDetail, projectLine, type CompanyProject } from './company';

	let { projects, companyName }: { projects: CompanyProject[]; companyName: string } = $props();

	const day = (d: string) => rowDay(d);
</script>

<List label="Projects" count={projects.length} columns={projects.some((p) => p.id) ? { name: 'Project', detail: 'State' } : undefined}>
	{#snippet empty()}<EmptyState line="{companyName} has no projects yet." />{/snippet}
	{#each projects as p, i (p.id ?? `${i}-${p.name}`)}
		{#if p.id}
			<ListRow name={p.name} href="/projects/{p.id}" detail={projectDetail(p, day)} testid="company-project" />
		{:else}
			<ListRow name={projectLine(p, day)} testid="company-project" />
		{/if}
	{/each}
</List>
