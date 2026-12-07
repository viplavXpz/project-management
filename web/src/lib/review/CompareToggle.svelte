<!--
	**Before**: hold it (or press it, or the key `C`) to see the same item in the version before, at the same
	frame, camera or zoom; let go and this version is back. A short press keeps it on until the next one, so
	it also works without holding. The page owns the stage; `compareFrame` clamps the frame to the other
	file's length and says so.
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
	import Tooltip from '$lib/ui/Tooltip.svelte';

	let {
		comparing = $bindable(false),
		otherLabel
	}: {
		comparing?: boolean;
		/** "Version 2", the version compared with. */
		otherLabel: string;
	} = $props();

	/** A press shorter than this is a switch, a longer one lasts while it is held. */
	const HOLD_MS = 350;
	let pressed: { at: number; was: boolean } | null = null;

	function onkey(e: KeyboardEvent) {
		if (e.key.toLowerCase() !== 'c' || e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
		const t = e.target as HTMLElement | null;
		if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName) || t.closest('[role="combobox"], [role="listbox"]'))) return;
		if (document.querySelector('[role="dialog"]')) return;
		comparing = !comparing;
	}
	function down(e: PointerEvent) {
		if (e.button !== 0) return;
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
		pressed = { at: e.timeStamp, was: comparing };
		comparing = true;
	}
	function up(e: PointerEvent) {
		const p = pressed;
		pressed = null;
		if (!p) return;
		comparing = e.timeStamp - p.at < HOLD_MS ? !p.was : false;
	}
</script>

<svelte:window onkeydown={onkey} />

<Tooltip text="Hold to see {otherLabel}">
	{#snippet children({ props })}
	<button
		{...props}
		type="button"
		class="btn quiet compare"
		aria-pressed={comparing}
		aria-keyshortcuts="C"
		onpointerdown={down}
		onpointerup={up}
		onpointercancel={() => {
			pressed = null;
			comparing = false;
		}}
		oncontextmenu={(e) => e.preventDefault()}
		onkeydown={(e) => {
			if (e.key !== 'Enter' && e.key !== ' ') return;
			e.preventDefault();
			if (!e.repeat) comparing = !comparing;
		}}
		data-testid="compare-toggle"
	>
		Before<span class="sr-only">: {comparing ? `showing ${otherLabel}` : `show ${otherLabel}`}</span>
	</button>
	{/snippet}
</Tooltip>

<style>
	.compare {
		touch-action: none;
		user-select: none;
		-webkit-user-select: none;
		-webkit-touch-callout: none;
	}
	.compare[aria-pressed='true'] {
		background: var(--text-strong);
		color: var(--bg);
	}
</style>
