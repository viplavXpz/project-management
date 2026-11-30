<script lang="ts">
	import ClientProject from '$lib/project/ClientProject.svelte';
	import StudioProject from '$lib/project/StudioProject.svelte';
	import StudioPeople from '$lib/project/StudioPeople.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// One save at a time for the whole page: every part saves through this.
	provideMutator();
</script>

<svelte:head>
	<title>{data.project.name} · Xperienz</title>
</svelte:head>

<!-- Going from one project straight to another starts fresh: no field copies carried over. -->
<!-- Plan 3, Task 19: the project's files (brief and references, final delivery). -->
<nav class="project-files" aria-label="Project files">
	<a href="/projects/{data.id}/brief">Brief and references</a>
	<a href="/projects/{data.id}/delivery">Final delivery</a>
</nav>

{#key data.id}
	{#if data.side === 'studio'}
		<StudioProject
			id={data.id}
			project={data.project}
			milestones={data.milestones}
			plan={data.plan}
			dateChanges={data.dateChanges}
			flags={data.flags}
			people={data.people}
			projectPeople={data.projectPeople}
			can={data.can}
		/>
		{#if data.studioPeople}
			<StudioPeople projectId={data.id} people={data.studioPeople} />
		{/if}
	{:else}
		<ClientProject
			id={data.id}
			projectPeople={data.projectPeople}
			project={data.project}
			milestones={data.milestones}
			plan={data.plan}
			dateChanges={data.dateChanges}
			can={data.can}
		/>
	{/if}
{/key}

<style>
	.project-files {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
		margin-bottom: var(--space-4);
	}
	.project-files a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
</style>
