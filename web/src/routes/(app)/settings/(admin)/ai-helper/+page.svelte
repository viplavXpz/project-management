<script lang="ts">
	import AiHelperSettings from '$lib/admin/AiHelperSettings.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
</script>

<svelte:head>
	<title>AI helper · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="AI helper" />

<AiHelperSettings settings={data.settings} readOnly={data.readOnly} />
