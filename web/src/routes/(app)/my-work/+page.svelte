<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import WorkList from '$lib/work/WorkList.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();

	// D19: My work refetches when the window gets focus (Plan 7's live updates replace it).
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
