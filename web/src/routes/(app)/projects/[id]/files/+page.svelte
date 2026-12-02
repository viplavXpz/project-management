<script lang="ts">
	import ClientFiles from '$lib/client/ClientFiles.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
</script>

<svelte:head>
	<title>Files · {data.name} · Xperienz</title>
</svelte:head>

<ClientFiles {data} />
