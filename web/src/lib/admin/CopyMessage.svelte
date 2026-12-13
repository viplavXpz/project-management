<script lang="ts">
	/**
	 * "Copy for the person who runs the server": a quiet button that puts a ready message on the
	 * clipboard (it may name the setting; the page never does). When the browser refuses the
	 * clipboard the message is shown to select and copy by hand, never lost.
	 */
	import { toast } from '$lib/ui/toast.svelte';

	let { text, label = 'Copy for the person who runs the server', name }: {
		text: string;
		label?: string;
		/** Names the button for a screen reader when several stand on one page ("… for WhatsApp"). */
		name?: string;
	} = $props();

	let manual = $state(false);

	async function copy() {
		try {
			await navigator.clipboard.writeText(text);
			manual = false;
			toast('Copied. Paste it into a message to the person who runs your server.');
		} catch {
			manual = true;
		}
	}
</script>

<div class="copy">
	<button type="button" class="btn quiet" aria-label={name ? `${label}: ${name}` : undefined} onclick={copy} data-testid="copy-for-server">{label}</button>
	{#if manual}
		<label class="by-hand">
			<span class="sr-only">Message to copy</span>
			<textarea class="input" readonly rows="5" value={text} onfocus={(e) => e.currentTarget.select()}></textarea>
		</label>
		<p class="hint">Your browser would not copy it. Select the message above and copy it yourself.</p>
	{/if}
</div>

<style>
	.copy {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	.by-hand,
	.by-hand textarea {
		width: 100%;
	}
	.hint {
		margin: 0;
		color: var(--text-2);
	}
</style>
