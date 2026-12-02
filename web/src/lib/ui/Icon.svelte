<script lang="ts">
	/** A decorative icon (never the only label of a control): 20px, 1.6 line, inherits the text colour. */
	let { path, size = 20 }: { path: string; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
	<path d={path} />
</svg>
