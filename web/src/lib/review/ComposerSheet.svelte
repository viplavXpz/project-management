<!--
	The comment box on a phone (QA-6): a sheet at the foot of the screen, never over the marked spot.
	The picture is pinned at the top of the room, so the sheet takes the room below it; with the
	keyboard up it rides on the keyboard (`visualViewport`), and the page is moved just enough that the
	mark stays visible above it. Not modal: the player and the picture stay usable.
-->
<script lang="ts">
	import { tick, type Snippet } from 'svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE } from '$lib/ui/icons';
	import { markDialogOpen } from '$lib/ui/dialog-flag';
	import { loopTab } from '$lib/ui/keyboard';
	import { scrollToRevealPoint } from './review-rules';

	let {
		label,
		at = null,
		onclose,
		onlift,
		children
	}: {
		label: string;
		/** Where the mark is on screen (viewport pixels), or the element a general comment hangs off. */
		at?: { x: number; y: number } | HTMLElement | null;
		onclose: () => void;
		/** How far the picture must move up for the mark to stay visible (pixels, 0 for not at all). */
		onlift?: (px: number) => void;
		children: Snippet;
	} = $props();

	let sheet: HTMLElement | undefined = $state();
	/** What the keyboard covers at the bottom. */
	let covered = $state(0);

	// A sheet over the foot of the screen (R8): `html[data-dialog-open]` while it shows.
	$effect(() => markDialogOpen());

	$effect(() => {
		const vv = window.visualViewport;
		if (!vv) return;
		const read = () => (covered = Math.max(0, window.innerHeight - vv.height - vv.offsetTop));
		read();
		vv.addEventListener('resize', read);
		vv.addEventListener('scroll', read);
		return () => {
			vv.removeEventListener('resize', read);
			vv.removeEventListener('scroll', read);
		};
	});

	$effect(() => {
		const node = sheet;
		void covered;
		const y = at && !(at instanceof HTMLElement) ? at.y : null;
		// On its side the sheet stands beside the picture: nothing to lift.
		if (!node || matchMedia('(max-height: 479px)').matches) return;
		void tick().then(() => onlift?.(Math.max(0, scrollToRevealPoint(y, node.getBoundingClientRect().top))));
		return () => onlift?.(0);
	});
</script>

<!-- Review 13.4: not modal, but Tab goes round inside it instead of leaving for the page's top. -->
<div class="sheet" role="dialog" tabindex="-1" aria-label={label} bind:this={sheet} style:bottom="{covered}px" data-testid="composer-sheet" data-bottom-bar onkeydown={(e) => loopTab(e, sheet)}>
	<button type="button" class="btn icon close" aria-label="Close" onclick={onclose}><Icon path={CLOSE} /></button>
	{@render children()}
</div>

<style>
	.sheet {
		position: fixed;
		inset: auto 0 0;
		z-index: 60;
		max-height: 60dvh;
		overflow-y: auto;
		padding: var(--space-3) var(--space-4) calc(var(--space-3) + env(safe-area-inset-bottom));
		background: var(--surface-1);
		border-radius: var(--radius-card) var(--radius-card) 0 0;
		box-shadow: var(--shadow-float);
	}
	.close {
		position: absolute;
		top: 0;
		right: var(--space-1);
	}
	/* A phone on its side: beside the picture, not over it. */
	@media (max-height: 479px) {
		.sheet {
			left: auto;
			width: min(22rem, 50vw);
			max-height: 100dvh;
			border-radius: 0;
		}
	}
</style>
