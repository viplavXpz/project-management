<script lang="ts">
	import { invalidate, invalidateAll } from '$app/navigation';
	import { onLive } from '$lib/live/connection.svelte';
	import { rowDay } from '$lib/format';
	import WorkList from '$lib/work/WorkList.svelte';
	import { accessBanner } from '$lib/work/labels';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();

	// Plan 7 (D26): a live hint about work or planning refetches the list at once (comments and
	// versions come through the page's own names, after a moment of quiet).
	$effect(() => onLive(['work', 'planning'], () => void invalidate('app:work')));

	// D19: My work also refetches when the window gets focus (the fallback when live is down).
	$effect(() => {
		const refresh = () => {
			if (document.visibilityState === 'visible') void invalidateAll();
		};
		window.addEventListener('focus', refresh);
		return () => window.removeEventListener('focus', refresh);
	});

	// A freelancer is told once, on the first screen, how long the access runs.
	const meta = $derived(
		data.me.access_ends_on ? `Your access runs until ${rowDay(data.me.access_ends_on)}. Dates are IST.` : 'Dates are IST.'
	);
	const banner = $derived(accessBanner(data.me.access_ends_on, data.work.today));
</script>

<svelte:head><title>My work · Xperienz</title></svelte:head>

<PageHeader title="My work" {meta} />
{#if banner}
	<p class="banner" role="status" data-testid="access-banner">{banner}</p>
{/if}
<WorkList view={data.work} me={data.me?.user_id ?? ''} accessEndsOn={data.me.access_ends_on ?? null} />

<style>
	.banner {
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-card);
		color: var(--text-strong);
		font: var(--t-strong);
	}
</style>
