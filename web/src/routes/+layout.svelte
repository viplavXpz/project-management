<script lang="ts">
	import { onMount } from 'svelte';
	import '$lib/theme/tokens.css';

	let { children } = $props();

	// Lets browser tests (and monitoring) know the page is interactive.
	onMount(() => document.documentElement.setAttribute('data-hydrated', 'true'));
</script>

{@render children()}
