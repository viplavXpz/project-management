<script lang="ts">
	/**
	 * PageHeader: the one head of every page. A breadcrumb line (`parent`, small, when the page is
	 * inside something), one `h1` (the focus target after a navigation or a save) with its status
	 * beside it, one meta line on its own row under the title, and the page's buttons and the rare
	 * actions in "..." at the right. No back arrows.
	 *
	 * ```svelte
	 * <PageHeader title="Alpha" meta="Kestrel, delivery Tue 22 Dec" menu={[{ label: 'Archive', onselect: archive }]}>
	 *   {#snippet status()}<Status kind="at_risk" text="At risk: Modelling is 3 days late" />{/snippet}
	 * </PageHeader>
	 * ```
	 */
	import type { Snippet } from 'svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import type { MenuEntry } from './types';

	let { title, parent, meta, menu, status, side }: {
		title: string;
		/** The page this one belongs to. */
		parent?: { label: string; href: string };
		/** One short line: text, or a snippet when it holds links. */
		meta?: string | Snippet;
		/** The "..." items; the menu is named "More for {title}". */
		menu?: MenuEntry[];
		/** A `Status`. */
		status?: Snippet;
		/** Right side, before "...": the page's one button, or the people. */
		side?: Snippet;
	} = $props();
</script>

<header class="ph">
	{#if parent}<a class="parent" href={parent.href}>{parent.label}</a>{/if}
	<div class="line">
		<div class="text">
			<div class="title">
				<h1 tabindex="-1">{title}</h1>
				{#if status}<div class="status">{@render status()}</div>{/if}
			</div>
			{#if typeof meta === 'string'}<p class="meta">{meta}</p>{:else if meta}<div class="meta">{@render meta()}</div>{/if}
		</div>
		{#if side || menu?.length}
			<div class="side">
				{@render side?.()}
				{#if menu?.length}<OverflowMenu label="More for {title}" items={menu} />{/if}
			</div>
		{/if}
	</div>
</header>

<style>
	.ph {
		margin: 0 0 var(--space-5);
	}
	.parent {
		display: flex;
		width: fit-content;
		align-items: center;
		min-height: var(--hit);
		font: var(--t-label);
		color: var(--text-2);
		text-decoration: none;
	}
	.parent:hover {
		color: var(--text-strong);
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
	h1:focus:not(:focus-visible) {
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
	@media (max-width: 767px) {
		.line {
			flex-wrap: wrap;
			gap: var(--space-2);
		}
		/* A title keeps at least its words whole: the buttons go under it instead. */
		.text {
			flex: 1 1 12rem;
		}
		.side {
			flex: 0 1 auto;
			max-width: 100%;
			flex-wrap: wrap;
		}
	}
</style>
