<script lang="ts">
	/**
	 * A number box with its unit inside it ("15 seconds", UI review finding 13): the box is the
	 * field's look (`.input`), the number sits in it and the unit stands right after the number, so
	 * the label need not say "(seconds)". Without `unit` it is a plain short number box, for a
	 * sentence ("under [50] % of the team's"). Everything else goes to the `input` (`id`, `min`,
	 * `max`, `aria-label`, `data-testid`, the Field's wiring `{...a.input}`).
	 */
	import type { HTMLInputAttributes } from 'svelte/elements';

	let { value = $bindable(), unit = '', ...rest }: { value?: number | string | null; unit?: string } & Omit<HTMLInputAttributes, 'value' | 'type' | 'class'> = $props();
</script>

<span class="box">
	<input class="num" type="number" inputmode="numeric" bind:value {...rest} />
	{#if unit}<span class="unit">{unit}</span>{/if}
</span>

<style>
	.box {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-3);
		background: var(--surface-2);
		color: var(--text-strong);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
	}
	.box:focus-within {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.num {
		/* The field fills the box's height: a tap anywhere in the box's row of it lands in the field. */
		align-self: stretch;
		width: 4.5ch;
		min-width: 0;
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		font-variant-numeric: tabular-nums;
		text-align: end;
		outline: none;
		appearance: textfield;
		-moz-appearance: textfield;
	}
	.num::-webkit-outer-spin-button,
	.num::-webkit-inner-spin-button {
		appearance: none;
		margin: 0;
	}
	.unit {
		color: var(--text-2);
	}
</style>
