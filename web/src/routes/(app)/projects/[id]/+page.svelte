<script lang="ts">
	import ClientProject from '$lib/project/ClientProject.svelte';
	import StudioProject from '$lib/project/StudioProject.svelte';
	import StudioPeople from '$lib/project/StudioPeople.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>{data.project.name} · Xperienz</title>
</svelte:head>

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
