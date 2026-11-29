<script lang="ts">
	import StudioProject from '$lib/project/StudioProject.svelte';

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
		can={data.can}
	/>
{:else}
	<p><a href="/">← All projects</a></p>
	<h1>{data.project.name}</h1>
{/if}
