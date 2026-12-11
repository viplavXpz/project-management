<script lang="ts">
	/**
	 * The setup checklist's block (spec Part 3; Task F2), first in the sidebar's foot and, on a
	 * phone, in More after the phone's state and Ask (R42): "Setup: 1 of 3" with a thin line of
	 * the share done, opening Settings > System > Setup; for a rep, "Connect your Google account",
	 * opening Email and calendar. A real link, its name the words it shows. Folded: the icon, the
	 * words as its name and as a tooltip on hover and keyboard focus (A11Y-2). What it says is
	 * `block()` (`$lib/setup/setup`); nothing is drawn without one.
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { navIcon } from '$lib/ui/icons';
	import type { Block } from '$lib/setup/setup';

	let { block, folded = false, onclick }: { block: Block | null; folded?: boolean; onclick?: () => void } = $props();
</script>

{#if block}
	<Tooltip text={block.text} side="right" delay={200} disabled={!folded} triggerProps={onclick ? { onclick } : {}}>
		{#snippet children({ props })}
			<a {...props} href={block.href} class="ui-navrow setup" class:folded class:lined={block.progress !== null} aria-label={block.text} data-testid="setup-block">
				<span class="ui-navrow__icon"><Icon path={navIcon(block.icon)} size={folded ? 20 : 19} /></span>
				<span class="ui-navrow__label">{block.text}</span>
				{#if block.progress !== null}
					<!-- The words say the count; the line only draws it. -->
					<span class="line" aria-hidden="true" data-testid="setup-line"><span style:width="{Math.round(block.progress * 100)}%"></span></span>
				{/if}
			</a>
		{/snippet}
	</Tooltip>
{/if}

<style>
	/* The line inside the row's own 34 px (the foot's room is the menu's). */
	.ui-navrow.setup.lined {
		padding-top: 4px;
		padding-bottom: 8px;
	}
	/* Its words whole ("Connect your Google account" takes two lines at 236 px), never cut. */
	.setup:not(.folded) :global(.ui-navrow__label) {
		white-space: normal;
		overflow-wrap: anywhere;
	}
	.line {
		position: absolute;
		left: 39px;
		right: 10px;
		bottom: 4px;
		height: 3px;
		border-radius: var(--radius-round);
		background: var(--surface-3);
		overflow: hidden;
	}
	.line > span {
		display: block;
		height: 100%;
		border-radius: inherit;
		background: var(--success);
	}
	.setup.folded .line {
		left: 10px;
		right: 10px;
		bottom: 3px;
	}
</style>
