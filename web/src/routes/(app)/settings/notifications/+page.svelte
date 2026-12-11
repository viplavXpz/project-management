<script lang="ts">
	import NotifySettings from '$lib/notify/NotifySettings.svelte';
	import { rowDay } from '$lib/format';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();

	// A freelancer is told when their access runs out (the API sends it with the person).
	const ends = $derived(data.me.access_ends_on ?? null);
</script>

<svelte:head><title>Notifications · Xperienz</title></svelte:head>

<div class="page">
	<!-- No page-level way back: in Settings the sidebar (on a phone More) starts with "Back to app". -->
	<PageHeader title="Notifications" />
	{#if ends}
		<p class="ends" data-testid="access-ends">Your access runs until {rowDay(ends)}.</p>
	{/if}
	<NotifySettings settings={data.settings} readOnly={!!data.me.preview_of} />
</div>

<style>
	.page {
		max-width: var(--read);
		margin: 0 auto;
	}
	.ends {
		margin: 0 0 var(--space-5);
		font: var(--t-strong);
		color: var(--text-strong);
	}
</style>
