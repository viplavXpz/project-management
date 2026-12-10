<script lang="ts">
	/** The foot of a settings section: the one Save, kept in view at the bottom while the form scrolls. */
	import type { Snippet } from 'svelte';
	let { children }: { children: Snippet } = $props();
</script>

<div class="foot">{@render children()}</div>

<style>
	.foot {
		position: sticky;
		flex: 1 1 100%;
		bottom: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		justify-content: flex-end;
		margin-top: var(--space-6);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
		background: var(--bg);
		z-index: 1;
	}
</style>
