<script lang="ts">
	/**
	 * ActionBar: the foot of a view where something is decided (the review's comment column, a plan
	 * table). One line of state, one main button chosen by that state, at most one quiet button,
	 * the rest in "...". On a desktop it sticks to the bottom of its own column; on a phone it is
	 * fixed to the screen's foot, right on the bottom bar when there is one: the note on a line of
	 * its own, the buttons under it.
	 *
	 * ```svelte
	 * <ActionBar label="Review" note="Uses round 1 of 3"
	 *   main={{ label: 'Send 3 comments', onclick: send, busy: m.busy, busyLabel: 'Sending' }}
	 *   menu={[{ label: 'General comment', onselect: general }]} />
	 * ```
	 *
	 * It reserves its height at the end of the page and for the browser's scrolling, so the
	 * focused control is never under it (WCAG 2.4.11), lifts the toasts (`data-bottom-bar`), and
	 * hides while a phone's keyboard is up. On a phone what stands right on it in the page (a state
	 * too long for its note, the lines over its buttons) is read with it: the toasts go above that
	 * too (`data-bar-space` marks the reserved space; the Toaster looks just before it).
	 */
	import ActionButton from './ActionButton.svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import { watchKeyboard } from './keyboard';
	import type { Action, MenuEntry } from './types';

	let { label, note, main, second, menu, testid = 'action-bar' }: {
		/** The group's name: "Review", "Plan". */
		label: string;
		/** One line, or two with a line break: whose comments, which round, by when. */
		note?: string;
		main?: Action;
		second?: Action;
		menu?: MenuEntry[];
		testid?: string;
	} = $props();

	let height = $state(0);
	let keyboard = $state(false);

	// A phone's keyboard shrinks the visual viewport, not the layout one (shared with the bottom bar).
	$effect(() => watchKeyboard((up) => (keyboard = up)));
	$effect(() => {
		const root = document.documentElement;
		// Above what is fixed under it too: the phone's bottom bar, the call strip (`--page-bottom`).
		root.style.scrollPaddingBottom = `calc(${height + 8}px + var(--page-bottom))`;
		return () => {
			root.style.scrollPaddingBottom = '';
		};
	});
</script>

<div class="space" aria-hidden="true" data-bar-space style:height="{height}px"></div>
<div class="bar" class:hidden={keyboard} role="group" aria-label={label} data-bottom-bar data-testid={testid} bind:offsetHeight={height}>
	{#if note}<p>{note}</p>{/if}
	<div class="buttons">
		<!-- The buttons may take two rows in a narrow column; "..." stays beside them, never alone on a
		     row of its own (round 5, 7.7: it fell under "Send for QC" and "Share with client" at 1366). -->
		{#if main || second}<div class="group">
			{#if main}<ActionButton action={main} />{/if}
			{#if second}<ActionButton action={second} look="quiet" />{/if}
		</div>{/if}
		{#if menu?.length}<OverflowMenu label="More for {label}" items={menu} />{/if}
	</div>
</div>

<style>
	.space {
		display: none;
	}
	/* It stands on what is fixed at the window's foot (`--page-bottom`: the phone's bottom bar, the
	   call strip), never under it (spec "Floating and fixed pieces"; Calls I made 8: they stack). */
	.bar {
		position: sticky;
		bottom: var(--page-bottom);
		z-index: var(--z-sticky);
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		background: var(--bg);
		border-top: 1px solid var(--border);
	}
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
		/* Two facts may stand on two lines. */
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
	.buttons {
		display: flex;
		align-items: flex-end;
		gap: var(--space-2);
	}
	.group {
		display: flex;
		flex: 1 1 auto;
		min-width: 0;
		/* Two long labels (D7's "Send for changes (uses a round)" beside "Approve with these notes
		   (no new round)") take two lines in a narrow column rather than run out of it. */
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	/* The column is narrow: its buttons share the width. A label stays on one line while it fits
	   on a line of its own; one longer than the column (D7's "Approve with these notes (no new
	   round)" at 768) breaks inside its button rather than run off the column. */
	.group > :global(.btn:not(.icon)) {
		flex: 1 1 auto;
		min-width: 0;
		text-align: center;
	}
	/* On a phone the note has a line of its own and the buttons the width under it, a long label
	   on a row by itself with "..." beside the last: beside the note they were squeezed to a word a
	   line and rode over the bar's edge (UI audit 23 Dec, 36). The bar grows to fit them. */
	@media (max-width: 767px) {
		.space {
			display: block;
		}
		.bar {
			position: fixed;
			inset: auto 0 var(--page-bottom);
			min-height: 60px;
			padding: var(--space-2) var(--space-4) calc(var(--space-2) + env(safe-area-inset-bottom));
		}
		p {
			display: -webkit-box;
			font-size: 13px;
			line-height: 18px;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			-webkit-box-orient: vertical;
			overflow: hidden;
		}
		/* 12rem each: two never share a row at 390, so neither label breaks; "..." sits beside the last. */
		.group > :global(.btn:not(.icon)) {
			flex: 1 1 12rem;
			padding: 0 var(--space-3);
		}
		.hidden {
			display: none;
		}
	}
	/* 400% zoom or a phone on its side: a stuck bar would eat the page. */
	@media (max-height: 479px) {
		.space {
			display: none;
		}
		.bar {
			position: static;
			max-height: none;
		}
	}
</style>
