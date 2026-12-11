<script lang="ts">
	/**
	 * Tooltip: a short label that appears when a control is hovered or focused (Bits UI Tooltip).
	 * For icon-only buttons and abbreviations.
	 *
	 * A tooltip is a bonus, never the only place something is said: touch screens have no hover,
	 * and the text vanishes on Escape or blur. Icon buttons still need their own `aria-label`;
	 * the tooltip repeats it for sighted mouse and keyboard users. Anything the person must read
	 * goes in visible text or a `Popover`.
	 *
	 * ```svelte
	 * <Tooltip text="Copy link">
	 *   {#snippet children({ props })}
	 *     <button {...props} aria-label="Copy link">⧉</button>
	 *   {/snippet}
	 * </Tooltip>
	 * ```
	 */
	import { Tooltip } from 'bits-ui';
	import type { Snippet } from 'svelte';

	let {
		text,
		side = 'top',
		delay = 400,
		disabled = false,
		triggerProps = {},
		children
	}: {
		/** The tooltip text: one short line. */
		text: string;
		side?: 'top' | 'right' | 'bottom' | 'left';
		/** Milliseconds of hover before it shows (keyboard focus shows it at once). Default 400. */
		delay?: number;
		/** True: no tooltip (the control keeps its props), as for a sidebar row whose name is shown. */
		disabled?: boolean;
		/** Another trigger's props (a Menu's or Popover's button that also has this tooltip): merged
		 *  into `props`, their event handlers chained, as Bits UI composes triggers. */
		triggerProps?: Record<string, unknown>;
		/** Draws the control: spread `props` onto it (a `<button>` or `<a>`). */
		children: Snippet<[{ props: Record<string, unknown> }]>;
	} = $props();
</script>

<Tooltip.Provider delayDuration={delay} skipDelayDuration={300}>
	<Tooltip.Root {disabled}>
		<Tooltip.Trigger {...triggerProps}>
			{#snippet child({ props })}
				{@render children({ props })}
			{/snippet}
		</Tooltip.Trigger>
		<Tooltip.Portal>
			<Tooltip.Content class="ui-tooltip" role="tooltip" {side} sideOffset={6} collisionPadding={8}>
				{text}
			</Tooltip.Content>
		</Tooltip.Portal>
	</Tooltip.Root>
</Tooltip.Provider>
