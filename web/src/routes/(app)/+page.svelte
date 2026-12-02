<script lang="ts">
	import ClientHome from '$lib/home/ClientHome.svelte';
	import StudioHome from '$lib/studio/StudioHome.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>{data.side === 'client' ? 'Your projects' : 'Home'} · Xperienz</title>
</svelte:head>

{#if data.side === 'client'}
	<ClientHome home={data.home} projects={data.clientProjects} />
{:else}
	<StudioHome {data} />
{/if}
