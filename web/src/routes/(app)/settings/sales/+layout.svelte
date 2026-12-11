<script lang="ts">
	/**
	 * Sales settings (Part 4), now in Settings (UI redesign): one section per page at
	 * `/settings/sales/<slug>`; Settings' own menu (the sidebar in settings mode, More on a phone)
	 * lists the sections. Each section saves with its own Save at the foot, or in place where it
	 * is a list.
	 */
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { children } = $props();
	provideMutator();
</script>

<svelte:head><title>Sales settings · Settings</title></svelte:head>

<PageHeader title="Sales settings" />
<div class="section">{@render children()}</div>

<style>
	.section {
		min-width: 0;
	}
</style>
