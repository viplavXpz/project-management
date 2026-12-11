<script lang="ts">
	/**
	 * Sales settings (Part 4), now in Settings (UI redesign): one section per page at
	 * `/settings/sales/<slug>`, its title the section's own name; Settings' own menu (the sidebar in settings mode, More on a phone)
	 * lists the sections. Each section saves with its own Save at the foot, or in place where it
	 * is a list.
	 */
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { children } = $props();
	provideMutator();
	// The page is named for what it is ("WhatsApp", "Team board"); "Sales settings" is where it is.
	const title = $derived(page.data.section?.label ?? 'Sales settings');
</script>

<svelte:head><title>Sales settings · Settings</title></svelte:head>

<PageHeader {title} meta={page.data.section ? 'Sales settings' : undefined} />
<div class="section">{@render children()}</div>

<style>
	.section {
		min-width: 0;
	}
</style>
