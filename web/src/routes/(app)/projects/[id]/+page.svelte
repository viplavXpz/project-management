<script lang="ts">
	import ClientProject from '$lib/project/ClientProject.svelte';
	import ProjectPage from '$lib/studio/ProjectPage.svelte';
	import ProjectReview from '$lib/review/ProjectReview.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// One save at a time for the whole page: every part saves through this.
	provideMutator();
</script>

<svelte:head>
	<title>{data.project.name} · Xperienz</title>
</svelte:head>

<!-- Going from one project straight to another starts fresh: no field copies carried over. -->
<!-- The links to the project's versions, brief and final delivery sit under its title, in the
     studio and client views (P-15: no longer above the back link and the heading). -->
{#key data.id}
	{#if data.side === 'studio'}
		<ProjectPage {data} />
	{:else}
		<ClientProject
			id={data.id}
			projectPeople={data.projectPeople}
			project={data.project}
			progress={data.progress}
			milestones={data.milestones}
			plan={data.plan}
			dateChanges={data.dateChanges}
			can={data.can}
		/>
		<ProjectReview projectId={data.id} audience="client" can={data.can} />
	{/if}
{/key}

