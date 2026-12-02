<script lang="ts">
	import ClientFiles from '$lib/client/ClientFiles.svelte';
	import StudioFiles from '$lib/studio/StudioFiles.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	// One save at a time for the whole page.
	provideMutator();
</script>

<svelte:head>
	<title>Files · {data.name} · Xperienz</title>
</svelte:head>

{#key data.id}
	{#if data.side === 'studio'}<StudioFiles {data} />{:else}<ClientFiles {data} />{/if}
{/key}
