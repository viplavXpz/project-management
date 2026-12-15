<script lang="ts">
	let {
		name,
		role = null,
		onexit,
		height = $bindable(0)
	}: {
		name: string;
		role?: string | null;
		onexit: () => void;
		/** Its drawn height: the shell's sticky pieces stand under it. */
		height?: number;
	} = $props();
</script>

<div class="banner" role="status" data-testid="preview-banner" bind:offsetHeight={height}>
	<span>{role ? `Viewing as the ${role} role` : `Viewing as ${name}`} — read-only</span>
	<button type="button" class="btn quiet" onclick={onexit}>Exit preview</button>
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
		background: var(--surface-3);
		color: var(--text-strong);
		border-bottom: 1px solid var(--control-line);
		font-weight: 600;
	}
	.btn {
		min-height: var(--hit);
		padding: 0 var(--space-4);
		background: var(--bg);
		color: var(--text-strong);
	}
	.btn:hover:not(:disabled) {
		background: var(--surface-3);
		color: var(--text-strong);
	}
</style>
