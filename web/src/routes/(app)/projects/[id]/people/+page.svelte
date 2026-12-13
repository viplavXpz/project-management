<script lang="ts">
	import ClientPeople from '$lib/client/ClientPeople.svelte';
	import StudioPeople from '$lib/studio/StudioPeople.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
</script>

<svelte:head>
	<title>People · {data.name} · Xperienz</title>
</svelte:head>

{#key data.id}
	{#if data.side === 'studio'}<StudioPeople {data} />{:else}<ClientPeople {data} />{/if}
{/key}
