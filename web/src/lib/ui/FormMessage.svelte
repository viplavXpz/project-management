<script lang="ts">
	import { tick } from 'svelte';

	/**
	 * The error for one form or card, shown right next to it (never at the top of the page).
	 * When a new message appears it is scrolled into view and announced.
	 */
	let { message, id }: { message: string; id?: string } = $props();
	let el: HTMLParagraphElement | undefined = $state();

	$effect(() => {
		if (message) tick().then(() => el?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }));
	});
</script>

{#if message}
	<p class="error-text form-message" role="alert" {id} bind:this={el} data-testid="form-message">
		<span aria-hidden="true">!</span>
		{message}
	</p>
{/if}

<style>
	.form-message {
		display: flex;
		gap: var(--space-2);
		align-items: baseline;
		margin: var(--space-2) 0;
		overflow-wrap: anywhere;
	}
	span {
		font-weight: 700;
	}
</style>
