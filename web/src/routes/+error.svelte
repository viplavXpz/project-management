<script lang="ts">
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { browser } from '$app/env';

	/** A page that could not be fetched because the device has no connection. */
	const offline = browser && navigator.onLine === false;
</script>

<svelte:head>
	<title>{page.status === 404 ? 'Not found' : 'Something went wrong'} · Xperienz</title>
</svelte:head>

<main class="wrap">
	<div class="card">
		{#if page.status === 404}
			<PageHeader title="Not found" />
			<p class="muted">This page doesn't exist, or you don't have access to it.</p>
		{:else if page.status === 503}
			<PageHeader title="Back in a moment" />
			<p class="muted">{page.error?.message ?? 'The portal is restarting, try again in a moment.'}</p>
			<p><a class="btn" href={page.url.pathname + page.url.search}>Try again</a></p>
		{:else if offline}
			<PageHeader title="You are offline" />
			<p class="muted">This page could not be loaded. Check your connection.</p>
			<p><a class="btn" href={page.url.pathname + page.url.search} data-sveltekit-reload>Try again</a></p>
		{:else}
			<PageHeader title="Something went wrong" />
			<p class="muted">Please try again in a moment.</p>
			<p><a class="btn" href={page.url.pathname + page.url.search} data-sveltekit-reload>Try again</a></p>
		{/if}
		<p><a class="btn quiet" href="/">Back to the start</a></p>
	</div>
</main>

<style>
	.wrap {
		min-height: 100dvh;
		display: grid;
		place-items: center;
		padding: var(--space-4);
	}
	.card {
		max-width: 28rem;
		width: 100%;
	}
</style>
