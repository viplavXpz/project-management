<script lang="ts">
	import { invalidate, invalidateAll } from '$app/navigation';
	import { onLive } from '$lib/live/connection.svelte';
	import WorkList from '$lib/work/WorkList.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();

	// Plan 7 (D26): a live hint about work or planning refetches the list at once.
	$effect(() =>
		onLive(['work', 'planning'], () => void invalidate((u) => u.pathname === '/api/me/work'))
	);

	// D19: My work also refetches when the window gets focus (the fallback when live is down).
	$effect(() => {
		const refresh = () => {
			if (document.visibilityState === 'visible') void invalidateAll();
		};
		window.addEventListener('focus', refresh);
		return () => window.removeEventListener('focus', refresh);
	});
</script>

<svelte:head><title>My work · Xperienz</title></svelte:head>

<div class="page">
	<h1>My work</h1>
	<WorkList view={data.work} />
</div>

<style>
	.page {
		max-width: 64rem;
	}
	h1 {
		margin-top: 0;
	}
</style>
