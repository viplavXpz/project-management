<script lang="ts">
	let { name, onexit }: { name: string; onexit: () => void } = $props();
</script>

<div class="banner" role="status" data-testid="preview-banner">
	<span>Viewing as {name} — read-only</span>
	<button type="button" class="btn" onclick={onexit}>Exit preview</button>
</div>

<style>
	.banner {
		position: sticky;
		top: 0;
		z-index: 10;
		display: flex;
		align-items: center;
		justify-content: center;
		flex-wrap: wrap;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-4);
		background: var(--accent);
		color: var(--on-accent);
		font-weight: 600;
	}
	.btn {
		min-height: 34px;
		padding: 0 var(--space-4);
		background: var(--on-accent);
		color: var(--text-strong);
	}
	.btn:hover:not(:disabled) {
		background: var(--surface-3);
		color: var(--text-strong);
	}
</style>
