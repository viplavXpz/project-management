<script lang="ts">
	/**
	 * PageHeader: the one head of every page. A "Back to <parent>" link (`parent`, when the page
	 * is inside something: see `BackLink`), one `h1` (the focus target after a navigation or a
	 * save) with its status beside it, one meta line on its own row under the title, and the
	 * page's buttons and the rare actions in "..." at the right.
	 *
	 * ```svelte
	 * <PageHeader title="Alpha" meta="Kestrel, delivery Tue 22 Dec" menu={[{ label: 'Archive', onselect: archive }]}>
	 *   {#snippet status()}<Status kind="at_risk" text="At risk: Modelling is 3 days late" />{/snippet}
	 * </PageHeader>
	 * ```
	 */
	import type { Snippet } from 'svelte';
	import BackLink from './BackLink.svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import type { MenuEntry } from './types';

	let { title, parent, exact = false, meta, menu, menuGuide, status, side }: {
		title: string;
		/** The page this one belongs to; `label` is its name, as in "Back to People". */
		parent?: { label: string; href: string };
		/** The back link always goes to `parent`, never to the page before (BackLink's `exact`). */
		exact?: boolean;
		/** One short line: text, or a snippet when it holds links. */
		meta?: string | Snippet;
		/** The "..." items; the menu is named "More for {title}". */
		menu?: MenuEntry[];
		/** The `data-guide` mark of "...", when a walk-through's button is inside it. */
		menuGuide?: string;
		/** A `Status`. */
		status?: Snippet;
		/** Right side, before "...": the page's one button, or the people. */
		side?: Snippet;
	} = $props();
</script>

<header class="ph">
	{#if parent}<BackLink {parent} {exact} />{/if}
	<div class="line">
		<div class="text">
			<div class="title">
				<h1 tabindex="-1">{title}</h1>
				{#if status}<div class="status">{@render status()}</div>{/if}
			</div>
			{#if typeof meta === 'string'}<p class="meta" data-testid="page-meta">{meta}</p>{:else if meta}<div class="meta">{@render meta()}</div>{/if}
		</div>
		{#if side || menu?.length}
			<div class="side">
				{@render side?.()}
				{#if menu?.length}<span class="more" data-guide={menuGuide}><OverflowMenu label="More for {title}" items={menu} /></span>{/if}
			</div>
		{/if}
	</div>
</header>

<style>
	.ph {
		margin: 0 0 var(--space-5);
	}
	.line {
		display: flex;
		align-items: flex-start;
		gap: var(--space-4);
	}
	.text {
		flex: 1;
		min-width: 0;
	}
	.title {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-4);
		min-height: var(--hit);
	}
	h1 {
		margin: 0;
		min-width: 0;
	}
	/* The heading takes the focus from code only (after a move or a save; it is not in the Tab
	   order), where a browser may still draw the ring and make the title look like a field (UI
	   audit 23 Dec, no. 52). */
	h1:focus {
		outline: none;
	}
	/* Always its own line under the title, never beside it. */
	.meta {
		margin: 0;
		color: var(--text-2);
	}
	.side {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
	}
	.more {
		display: inline-flex;
	}
	.status {
		min-width: 0;
		max-width: 100%;
	}
	@media (max-width: 767px) {
		/* A settings page inside another (a person under Staff, a role under Roles) has its own way
		   back: the phone's "Settings" link above it goes, so there is one back link, not two in two
		   looks (UI audit 24 Dec, no. 24). "Settings" stays on More in the bottom bar. */
		:global(main:has(.ph > .back-link) > .phone-only:has(> .settings-back)) {
			display: none;
		}
		/* A long reason ("Modelling is 3 days late") wraps inside the pill instead of widening the page. */
		.status :global(.ui-pill) {
			height: auto;
			min-height: 22px;
			padding-block: 2px;
			white-space: normal;
		}
		.status :global(.ui-pill > span) {
			overflow: visible;
			text-overflow: clip;
		}
		.line {
			flex-wrap: wrap;
			gap: var(--space-2);
		}
		/* The buttons stand beside the title when the title fits on one line with them, and go
		   under it otherwise ("Companies" keeps "Add company" beside it; "15 things need you" puts
		   "New project" under it instead of breaking the title: UI audit 23 Dec, nos. 17 and 32). */
		.text {
			flex: 1 1 auto;
		}
		.side {
			flex: 0 1 auto;
			max-width: 100%;
			flex-wrap: wrap;
		}
		/* With no button ("side" not given, or drawing nothing for this reader), "..." alone never
		   takes a row of its own under the meta: it stays at the right end of the title line, on the
		   content edge (round 6, ui 8). */
		.line:has(> .side > .more:only-child) {
			flex-wrap: nowrap;
		}
		.line:has(> .side > .more:only-child) > .text {
			flex: 1 1 0;
		}
	}
</style>
