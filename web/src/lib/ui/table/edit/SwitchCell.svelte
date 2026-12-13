<script lang="ts">
	/** Yes/no: starting the edit flips the switch and saves it at once; the cell stays selected. */
	import { onMount } from 'svelte';

	let { value, onsave }: {
		value: boolean;
		onsave: (value: boolean, move: 'stay') => void;
	} = $props();

	const was = (() => value)();
	onMount(() => onsave(!was, 'stay'));
</script>
