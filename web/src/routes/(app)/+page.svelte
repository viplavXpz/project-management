<script lang="ts">
	import ClientHome from '$lib/client/ClientHome.svelte';
	import StudioProjects from '$lib/home/StudioProjects.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>{data.side === 'client' ? 'Your projects' : 'Home'} · Xperienz</title>
</svelte:head>

{#if data.side === 'client'}
	<ClientHome home={data.home} projects={data.clientProjects} />
{:else}
	<StudioProjects {data} />
{/if}
