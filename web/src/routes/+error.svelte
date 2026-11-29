<script lang="ts">
	import { page } from '$app/state';
</script>

<svelte:head>
	<title>{page.status === 404 ? 'Not found' : 'Something went wrong'} · Xperienz</title>
</svelte:head>

<main class="wrap">
	<div class="card">
		{#if page.status === 404}
			<h1>Not found</h1>
			<p class="muted">This page doesn't exist, or you don't have access to it.</p>
		{:else if page.status === 503}
			<h1>Back in a moment</h1>
			<p class="muted">{page.error?.message ?? 'The portal is restarting, try again in a moment.'}</p>
			<p><a class="btn" href={page.url.pathname + page.url.search}>Try again</a></p>
		{:else}
			<h1>Something went wrong</h1>
			<p class="muted">Please try again in a moment.</p>
		{/if}
		<p><a class="btn secondary" href="/">Back to the start</a></p>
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
