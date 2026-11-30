<!--
	Compare (key `C`): switch the stage between this version's file and the slot's file in the
	version a comment was made on (or the previous version of the item), at the same frame or
	camera. The page owns the stage; this control says which version to show and the frame to
	keep (`compareFrame`): clamped to the other file's length, with "Frames differ: the video
	length changed" when it had to clamp.
-->
<script module lang="ts">
	/** The frame to show on the other file: the same one, clamped to its length. */
	export function compareFrame(
		frame: number,
		otherFrameCount: number | null | undefined
	): { frame: number; note: string | null } {
		if (otherFrameCount == null || otherFrameCount <= 0) return { frame, note: null };
		if (frame < otherFrameCount) return { frame, note: null };
		return { frame: otherFrameCount - 1, note: 'Frames differ: the video length changed' };
	}
</script>

<script lang="ts">
	let {
		comparing = $bindable(false),
		otherLabel,
		disabled = false
	}: {
		comparing?: boolean;
		/** "Version 2", the version compared with. */
		otherLabel: string;
		disabled?: boolean;
	} = $props();

	function onkey(e: KeyboardEvent) {
		if (disabled || e.key.toLowerCase() !== 'c' || e.ctrlKey || e.metaKey || e.altKey) return;
		const t = e.target as HTMLElement | null;
		if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
		comparing = !comparing;
	}
</script>

<svelte:window onkeydown={onkey} />

<button
	type="button"
	class="btn secondary compare"
	aria-pressed={comparing}
	aria-keyshortcuts="C"
	{disabled}
	onclick={() => (comparing = !comparing)}
	data-testid="compare-toggle"
>
	{comparing ? `Showing ${otherLabel}` : `Compare with ${otherLabel}`}
</button>

<style>
	.compare {
		min-height: 44px;
	}
</style>
