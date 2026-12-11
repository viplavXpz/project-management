<script lang="ts">
	/**
	 * The phone's bottom bar (spec Part 1, under 768 px): the person's first three items (R22,
	 * `barItems`) with their counts, then More. A `nav` (A11Y-3) carrying `data-bottom-bar`, so
	 * toasts lift over it. It hides while a dialog or sheet is open (`html[data-dialog-open]`, R8)
	 * and while the on-screen keyboard is up (the rule `ActionBar` uses; `html[data-keyboard]` and
	 * `--keyboard-cover`, so its room becomes the keyboard's and what stands on it rides on the
	 * keyboard, at the visible foot), and stops being fixed
	 * on a short window (under 480 px high: a phone on its side, 400% zoom).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { MENU, navIcon } from '$lib/ui/icons';
	import { flagKeyboard } from '$lib/ui/keyboard';
	import { countLabel, countView, type NavCounts } from './counts.svelte';
	import type { NavItem } from './items';

	let {
		items,
		counts = {},
		onmore,
		moreOpen = false,
		more = null,
		moreButton = $bindable()
	}: {
		/** `barItems(mainGroups(...))`. */
		items: NavItem[];
		counts?: NavCounts;
		/** More was pressed: open the More sheet. */
		onmore: () => void;
		/** The More sheet is open. */
		moreOpen?: boolean;
		/** The counts that live inside More (`moreMark`): a dot on More and words in its name. */
		more?: { words: string; accent: boolean } | null;
		/** The More button (the sheet gives the focus back to it). */
		moreButton?: HTMLButtonElement;
	} = $props();

	let keyboard = $state(false);
	$effect(() => flagKeyboard((up) => (keyboard = up)));
</script>

<div class="space" aria-hidden="true"></div>
<nav class="bar" class:hidden={keyboard} aria-label="Bottom bar" data-bottom-bar data-testid="bottom-bar">
	{#each items as item (item.id)}
		{@const view = countView(item.count, counts)}
		<a href={item.href} class="tab" aria-current={item.current ? 'page' : undefined} aria-label={countLabel(item.label, view)} data-guide="nav-{item.id}">
			<span class="icon"><Icon path={navIcon(item.icon)} size={22} /></span>
			<span class="word">{item.label}</span>
			{#if view}<span class="chip" class:accent={view.accent} aria-hidden="true" data-chip={view.chip}></span>{/if}
		</a>
	{/each}
	<button
		type="button"
		class="tab"
		bind:this={moreButton}
		aria-haspopup="dialog"
		aria-expanded={moreOpen}
		aria-label={more ? `More, ${more.words}` : undefined}
		onclick={onmore}
		data-testid="bottom-bar-more"
	>
		<span class="icon"><Icon path={MENU} size={22} /></span>
		{#if more}<span class="dot" class:accent={more.accent} aria-hidden="true" data-testid="more-dot"></span>{/if}
		<span class="word">More</span>
	</button>
</nav>

<style>
	/* The bar's room at the end of the page, so the last row is never under it; with the keyboard
	   up, the keyboard's (`--keyboard-cover`), so the last row can be scrolled up above it. */
	.space {
		height: calc(var(--bottom-bar) + env(safe-area-inset-bottom));
	}
	:global(html[data-keyboard]) .space {
		height: max(var(--keyboard-cover, 0px), calc(var(--bottom-bar) + env(safe-area-inset-bottom)));
	}
	.bar {
		position: fixed;
		inset: auto 0 0;
		z-index: var(--z-sticky);
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: 1fr;
		min-height: var(--bottom-bar);
		padding-bottom: env(safe-area-inset-bottom);
		background: var(--surface-1);
		border-top: 1px solid var(--border);
	}
	.tab {
		position: relative;
		display: grid;
		justify-items: center;
		align-content: center;
		gap: 2px;
		min-height: var(--hit);
		padding: 6px 0 var(--space-2);
		border: 0;
		background: none;
		color: var(--text-2);
		font: var(--t-tiny);
		text-decoration: none;
		cursor: pointer;
	}
	.tab:hover,
	.tab[aria-current='page'],
	.tab[aria-expanded='true'] {
		color: var(--text-strong);
	}
	.tab[aria-current='page'] .word {
		font-weight: 600;
	}
	.tab:focus-visible {
		outline-offset: -2px;
	}
	.icon {
		display: inline-flex;
	}
	.word {
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* Beside the icon's top right (the icon is 22 px wide, centred), never over it. */
	.chip {
		position: absolute;
		top: 2px;
		left: calc(50% + 13px);
		display: inline-flex;
		align-items: center;
		gap: 3px;
		padding: 0 5px;
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	/* The number, drawn from data-chip: the tab's visible text is its label (label in name). */
	.chip::after {
		content: attr(data-chip);
	}
	.dot {
		position: absolute;
		top: 5px;
		left: calc(50% + 13px);
		width: 9px;
		height: 9px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	.dot.accent {
		background: var(--tone-orange);
	}
	.chip.accent::before {
		content: '';
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--tone-orange);
	}
	/* A dialog or sheet is open (R8), or the keyboard is up: nothing of the bar can be pressed. */
	:global(html[data-dialog-open]) .bar,
	.hidden {
		display: none;
	}
	/* 400% zoom or a phone on its side: a stuck bar would eat the page (as ActionBar). */
	@media (max-height: 479px) {
		.space {
			display: none;
		}
		.bar {
			position: static;
		}
	}
</style>
