<script lang="ts">
	import StudioProjects from '$lib/home/StudioProjects.svelte';

	let { data } = $props();
</script>

<svelte:head><title>Projects · Xperienz</title></svelte:head>

<StudioProjects {data} base="/projects" />
