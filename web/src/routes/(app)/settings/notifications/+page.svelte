<script lang="ts">
	import NotifySettings from '$lib/notify/NotifySettings.svelte';
	import { rowDay } from '$lib/format';
	import BackLink from '$lib/ui/BackLink.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();

	// A freelancer is told when their access runs out (the API sends it with the person).
	const isClient = $derived(data.me.side === 'client');
	const ends = $derived(data.me.access_ends_on ?? null);
</script>

<svelte:head><title>Notification settings · Settings · Xperienz</title></svelte:head>

<div class="page">
	<!-- A studio person has the sidebar's "Back to app"; a client has no sidebar, so the page carries the way back. -->
	{#if isClient}<BackLink parent={{ label: 'Notifications', href: '/notifications' }} />{/if}
	<PageHeader title="Notification settings" />
	{#if ends}
		<p class="ends" data-testid="access-ends">Your access runs until {rowDay(ends)}.</p>
	{/if}
	<NotifySettings settings={data.settings} readOnly={!!data.me.preview_of} client={isClient} />
</div>

<style>
	/* Under the top bar (a client) the page is the client's centred column, as the other client
	   pages; beside the sidebar it starts at the page's left edge (review 3.1). */
	:global([data-shell='top']) .page {
		margin: 0 auto;
	}
	.page {
		max-width: var(--read);
		/* The last button is never under the phone's bottom bar. */
		padding-bottom: var(--page-bottom, 0px);
	}
	.ends {
		margin: 0 0 var(--space-5);
		font: var(--t-strong);
		color: var(--text-strong);
	}
</style>
