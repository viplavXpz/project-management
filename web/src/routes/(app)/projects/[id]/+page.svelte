<script lang="ts">
	import ClientProject from '$lib/project/ClientProject.svelte';
	import StudioProject from '$lib/project/StudioProject.svelte';
	import ProjectReview from '$lib/review/ProjectReview.svelte';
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
<!-- The links to the project's versions, brief and final delivery sit under its title, in the
     studio and client views (P-15: no longer above the back link and the heading). -->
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
			history={data.history}
			contact={data.contact}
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
			history={data.history}
			progress={data.progress}
			milestones={data.milestones}
			plan={data.plan}
			dateChanges={data.dateChanges}
			can={data.can}
		/>
	{/if}
	<ProjectReview projectId={data.id} audience={data.side} can={data.can} />
{/key}

