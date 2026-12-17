<script lang="ts">
	import { onMount } from 'svelte';
	import '$lib/theme/tokens.css';
	import '$lib/theme/ui-kit.css';
	import { detectTimeZone } from '$lib/notify/timezone';
	import { setReactiveZone } from '$lib/zone.svelte';
	import ConfirmHost from '$lib/ui/ConfirmHost.svelte';
	import Toaster from '$lib/ui/Toaster.svelte';
	import { installUnsavedGuard } from '$lib/ui/unsaved.svelte';

	let { children } = $props();

	// The one "Leave without saving?" for the whole app, and Back closes an open dialog (1.1, 5.4).
	installUnsavedGuard();

	// Lets browser tests (and monitoring) know the page is interactive.
	// Times are read in the viewer's own zone: the browser's, until a stored one is known.
	onMount(() => {
		setReactiveZone(detectTimeZone());
		document.documentElement.setAttribute('data-hydrated', 'true');
	});
</script>

<svelte:head>
	<title>Xperienz</title>
</svelte:head>

{@render children()}
<Toaster />
<ConfirmHost />

