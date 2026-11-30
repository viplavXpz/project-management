<script lang="ts">
	import { onMount } from 'svelte';
	import '$lib/theme/tokens.css';
	import '$lib/theme/ui-kit.css';
	import ConfirmHost from '$lib/ui/ConfirmHost.svelte';
	import RecordDecisionHost from '$lib/ui/RecordDecisionHost.svelte';
	import Toaster from '$lib/ui/Toaster.svelte';

	let { children } = $props();

	// Lets browser tests (and monitoring) know the page is interactive.
	onMount(() => document.documentElement.setAttribute('data-hydrated', 'true'));
</script>

<svelte:head>
	<title>Xperienz</title>
</svelte:head>

{@render children()}
<Toaster />
<ConfirmHost />
<RecordDecisionHost />
