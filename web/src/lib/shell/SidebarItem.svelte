<script lang="ts">
	/**
	 * One item of the sidebar (and of the More sheet): a real link with its icon, its words and its
	 * count. Its accessible name is the label, then the count's words ("Inbox, 2 waiting": R23),
	 * folded or open. Folded: the icon alone, the count a small number on it, the name as a tooltip on hover and on
	 * keyboard focus (A11Y-2).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { navIcon } from '$lib/ui/icons';
	import { countLabel, type CountView } from './counts.svelte';
	import type { NavItem } from './items';

	let {
		item,
		view = null,
		folded = false,
		currentAs = 'page',
		onclick
	}: {
		/** With its `id`, a walk-through step can point at it (`data-guide="nav-<id>"`). */
		item: Pick<NavItem, 'label' | 'href' | 'icon' | 'current'> & { id?: string };
		/** Its count, if it has one now. */
		view?: CountView | null;
		folded?: boolean;
		/** What `current` says: `page` (this link is the page shown) or `true` (the place the
		 *  person is in, its link going elsewhere: Settings' row while in Settings). */
		currentAs?: 'page' | 'true';
		/** Followed (the More sheet closes). */
		onclick?: () => void;
	} = $props();

	const label = $derived(countLabel(item.label, view));
</script>

<Tooltip text={label} side="right" delay={200} disabled={!folded} triggerProps={onclick ? { onclick } : {}}>
	{#snippet children({ props })}
		<a
			{...props}
			href={item.href}
			class="ui-navrow"
			class:folded
			aria-current={item.current ? currentAs : undefined}
			aria-label={label}
			data-nav-item
			data-marked={view ? '' : undefined}
			data-guide={item.id ? `nav-${item.id}` : undefined}
		>
			<span class="ui-navrow__icon"><Icon path={navIcon(item.icon)} size={folded ? 20 : 19} /></span>
			<span class="ui-navrow__label">{item.label}</span>
			{#if view}
				{#if folded}
					<!-- Review 5.7: the rail keeps the number itself, not a dot. -->
					<span class="ui-navrow__dot rail-count" class:accent={view.accent} aria-hidden="true" data-chip={view.chip}></span>
				{:else}
					<!-- The number is drawn from data-chip (CSS), so the item's visible text is its label and
					     its name starts with it ("Today, 18 of 50 called": label in name, WCAG 2.5.3). -->
					<span class="ui-navrow__chip" class:accent={view.accent} aria-hidden="true" data-chip={view.chip}></span>
				{/if}
			{/if}
		</a>
	{/snippet}
</Tooltip>

<style>
	/* The folded rail's count: the number on the button's top-right corner (review 5.7), clear of
	   the glyph but for its very corner (round 3, ui 8: one step in, it covered the Home and Parked
	   icons). Anchored from the right edge, so a two-digit count grows inward, never past the rail
	   where it was cut (UI audit 24 Dec, no. 18); the menu clips anything beyond the button. */
	.rail-count {
		top: 0;
		right: 0;
		left: auto;
		width: auto;
		min-width: 14px;
		height: 14px;
		padding: 0 3px;
		/* A thin ring, not the dot's 2 px border: the pill stays small, off the glyph but its corner. */
		border: 0;
		box-shadow: 0 0 0 1px var(--surface-1);
		border-radius: var(--radius-round);
		/* Dark on the light dot and on the orange one alike; 12 px, the smallest text (system 3.6). */
		color: var(--bg);
		font: var(--t-tiny);
		line-height: 14px;
		text-align: center;
		/* "15" stays one number on the icon's corner, never "1" over "5" (UI audit 23 Dec, no. 70). */
		white-space: nowrap;
	}
	.rail-count::after {
		content: attr(data-chip);
	}
</style>
