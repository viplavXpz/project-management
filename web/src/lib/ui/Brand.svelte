<script lang="ts">
	/**
	 * Brand: the Xperienz logo and name. The name stays real text (read out, and found by tests);
	 * the logo is decoration next to it.
	 */
	let {
		size = 28,
		name = 'Xperienz',
		showName = true
	}: {
		/** Logo height in px. */
		size?: number;
		/** "Xperienz", or "Xperienz Sales" in the sidebar of someone with sales items only. */
		name?: string;
		/** False: the logo alone (the folded sidebar); say the name elsewhere. */
		showName?: boolean;
	} = $props();
</script>

<span class="ui-brand">
	<img src="/brand/logo.png" alt="" width={Math.round((size * 216) / 232)} height={size} />
	{#if showName}<span class="brand-name">{name}</span>{/if}
</span>

<style>
	.ui-brand {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		letter-spacing: 0.02em;
	}
	img {
		display: block;
		flex: none;
	}
</style>
