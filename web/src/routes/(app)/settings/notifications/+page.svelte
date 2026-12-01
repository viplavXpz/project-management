<script lang="ts">
	import NotifySettings from '$lib/notify/NotifySettings.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
</script>

<svelte:head><title>Notification settings · Xperienz</title></svelte:head>

<div class="page">
	<h1>Notification settings</h1>
	<p class="muted lead">
		Choose what reaches you by email and WhatsApp. Everything also shows in your
		<a href="/notifications">notifications</a> in the portal.
	</p>
	<NotifySettings settings={data.settings} readOnly={!!data.me.preview_of} />
</div>

<style>
	.page {
		max-width: 52rem;
	}
	h1 {
		margin-top: 0;
	}
	.lead {
		margin-bottom: var(--space-5);
	}
</style>
