<script lang="ts">
	import { page } from '$app/state';
</script>

<!-- Errors inside the signed-in area keep the header (and the preview banner, so an Admin can
     always exit a preview). -->
<svelte:head>
	<title>{page.status === 404 ? 'Not found' : 'Something went wrong'} · Xperienz</title>
</svelte:head>

<div class="card box">
	{#if page.status === 404}
		<h1>Not found</h1>
		<p class="muted">This page doesn't exist, or you don't have access to it.</p>
	{:else}
		<h1>Something went wrong</h1>
		<p class="muted">Please try again in a moment.</p>
	{/if}
	<p><a class="btn secondary" href="/">Back to your projects</a></p>
</div>

<style>
	.box {
		max-width: 28rem;
		margin: var(--space-6) auto;
	}
</style>
