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
		children
	}: {
		/** The tooltip text: one short line. */
		text: string;
		side?: 'top' | 'right' | 'bottom' | 'left';
		/** Milliseconds of hover before it shows (keyboard focus shows it at once). Default 400. */
		delay?: number;
		/** Draws the control: spread `props` onto it (a `<button>` or `<a>`). */
		children: Snippet<[{ props: Record<string, unknown> }]>;
	} = $props();
</script>

<Tooltip.Provider delayDuration={delay} skipDelayDuration={300}>
	<Tooltip.Root>
		<Tooltip.Trigger>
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
