<script lang="ts">
	/**
	 * The diamond of a client date on the timeline, with how it was agreed on hover and focus (D7):
	 * "Client date 12 Dec · Agreed for the client on a call, 2 Dec". Out of the tab order (the
	 * bar's own name and details carry the same words for keyboard and screen-reader users).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { DIAMOND } from '$lib/ui/icons';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { formatDay } from './dates';
	import { agreedSentence } from './layout';
	import type { ScheduleAgreedHow } from './types';

	let { date, how, left }: { date: string; how?: ScheduleAgreedHow; left: number } = $props();

	const text = $derived(`Client date ${formatDay(date)}. ${agreedSentence(how)}`);
</script>

<span class="line" style="left:{left}px" aria-hidden="true"></span>
<Tooltip {text} delay={150}>
	{#snippet children({ props })}
		<button
			{...props}
			type="button"
			class="diamond"
			tabindex="-1"
			data-agreed={date}
			aria-label={text}
			style="left:{left - 8}px"><Icon path={DIAMOND} size={14} /></button
		>
	{/snippet}
</Tooltip>

<style>
	.line {
		position: absolute;
		top: 0;
		bottom: 0;
		width: 0;
		border-left: 2px solid var(--text-strong);
		pointer-events: none;
		z-index: 1;
	}
	.diamond :global(path) {
		fill: currentColor;
	}
	.diamond {
		position: absolute;
		top: -2px;
		width: 16px;
		height: 16px;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-strong);
		display: inline-flex;
		align-items: center;
		justify-content: center;
		cursor: help;
		z-index: 3;
	}
	/* A 24 px target around the 16 px diamond. */
	.diamond::after {
		content: '';
		position: absolute;
		inset: -4px;
	}
</style>
