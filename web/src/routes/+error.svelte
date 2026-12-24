<script lang="ts">
	/**
	 * The last-resort error page: SvelteKit shows it when the signed-in area itself could not be
	 * loaded (a restart, or no connection while moving between pages; the signed-in area's own
	 * errors are `(app)/+error.svelte`). When the person was already inside the app in this tab, it
	 * is drawn inside the app's menu, with its way out (UI audit 24 Dec, no. 25); on a first load
	 * (nobody known yet) it stands alone. Review 5.5: the tab's
	 * title says what the heading says, focus goes to the heading, and the page tries again by
	 * itself as soon as the connection is back (and every 10 s while the portal restarts).
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { browser } from '$app/env';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { shownMe } from '$lib/shell/shown-me.svelte';
	import AppLayout from './(app)/+layout.svelte';

	/** Who was signed in on the page before, in this tab (never on the server). */
	const me = browser ? shownMe.value : null;

	/** A page that could not be fetched because the device has no connection. */
	let offline = $state(browser && navigator.onLine === false);
	const heading = $derived(
		page.status === 404 ? 'Not found' : page.status === 503 ? 'Back in a moment' : offline ? 'You are offline' : 'Something went wrong'
	);
	const here = $derived(page.url.pathname + page.url.search);

	let box = $state<HTMLElement>();
	let retrying = $state(false);
	function again() {
		retrying = true;
		window.location.assign(here);
	}

	onMount(() => {
		box?.querySelector<HTMLElement>('h1')?.focus();
		const online = () => {
			offline = false;
			if (page.status !== 404) again();
		};
		const gone = () => (offline = true);
		window.addEventListener('online', online);
		window.addEventListener('offline', gone);
		// The portal restarting answers again in a moment: look every 10 s.
		const timer = page.status === 503 ? setInterval(again, 10_000) : undefined;
		return () => {
			window.removeEventListener('online', online);
			window.removeEventListener('offline', gone);
			clearInterval(timer);
		};
	});
</script>

<svelte:head>
	<title>{heading} · Xperienz</title>
</svelte:head>

{#snippet content()}
	<div class="card" bind:this={box}>
		<PageHeader title={heading} />
		{#if page.status === 404}
			<p class="muted">This page doesn't exist, or you don't have access to it.</p>
		{:else if page.status === 503}
			<p class="muted" role="status">{page.error?.message ?? 'The portal is restarting, try again in a moment.'} This page tries again by itself.</p>
		{:else if offline}
			<p class="muted" role="status">This page could not be loaded. It opens by itself when the connection is back.</p>
		{:else}
			<p class="muted">Please try again in a moment. Check your connection if it keeps happening.</p>
		{/if}
		<p class="ways">
			{#if page.status !== 404}
				<button type="button" class="btn" onclick={again} aria-disabled={retrying}>{retrying ? 'Trying again…' : 'Try again'}</button>
			{/if}
			<!-- One way out beside "Try again" (UI audit 23 Dec, no. 51): Back when there is a page
			     before this one, the start otherwise. -->
			{#if browser && history.length > 1}
				<button type="button" class="btn quiet" onclick={() => history.back()}>Back</button>
			{/if}
			{#if !(browser && history.length > 1) || page.status === 404}
				<a class="btn quiet" href="/" data-sveltekit-reload>Back to the start</a>
			{/if}
		</p>
	</div>
{/snippet}

{#if me}
	<AppLayout data={{ me } as never}>{@render content()}</AppLayout>
{:else}
	<main class="wrap">
		{@render content()}
	</main>
{/if}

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
	.ways {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
</style>
