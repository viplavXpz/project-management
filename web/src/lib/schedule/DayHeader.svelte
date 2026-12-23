<script lang="ts">
	/**
	 * The timeline's sticky day header (D9, D12): only the days in view are drawn. Month names
	 * label the top line (one cell per month, the name cut to fit); the day numbers and weekday initials show when there is room. Holidays
	 * carry their name in a tooltip (and, as text, in the legend and the list view).
	 */
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { dayFromNumber, formatDay, isWorking, shortWeekday } from './dates';
	import { monthSegments } from './header';

	let {
		canvasStartN,
		first,
		last,
		dayWidth,
		nameWidth,
		weekdays,
		holidays,
		todayN
	}: {
		canvasStartN: number;
		/** Visible day indexes (from the canvas's first day). */
		first: number;
		last: number;
		dayWidth: number;
		nameWidth: number;
		weekdays: readonly number[];
		holidays: ReadonlyMap<string, string>;
		todayN: number;
	} = $props();

	interface Cell {
		i: number;
		day: string;
		working: boolean;
		holiday?: string;
		weekStart: boolean;
	}
	const cells = $derived.by(() => {
		const out: Cell[] = [];
		for (let i = first; i <= last; i++) {
			const day = dayFromNumber(canvasStartN + i);
			out.push({
				i,
				day,
				working: isWorking(day, weekdays, holidays.has(day) ? [day] : []),
				holiday: holidays.get(day),
				weekStart: shortWeekday(day) === 'Mon'
			});
		}
		return out;
	});
	// One segment per month, each as wide as its own days, so names never overprint.
	const months = $derived(monthSegments(canvasStartN, first, last, dayWidth));
	const showNumbers = $derived(dayWidth >= 20);
	const showWeekday = $derived(dayWidth >= 32);
	/** "Mo 21" needs about 40 px: narrower days (the month zoom) get the weekday's letter, "M 21", so
	 *  labels never run together or cut today's to "We 2" (UI audit 23 Dec, 45). */
	const weekday = (day: string) => shortWeekday(day).slice(0, dayWidth >= 44 ? 2 : 1);
	const showWeeks = $derived(dayWidth >= 8 && dayWidth < 20);
</script>

<div class="labels" aria-hidden="true">
	{#each months as m (m.index)}
		<span class="month" style="left:{nameWidth + m.index * dayWidth}px;width:{m.days * dayWidth}px">{m.text}</span>
	{/each}
</div>
<div class="days">
	{#each cells as c (c.i)}
		{#if c.holiday}
			<Tooltip text={`Holiday: ${c.holiday}, ${formatDay(c.day)}`} delay={150}>
				{#snippet children({ props })}
					<button
						{...props}
						type="button"
						tabindex="-1"
						class="day off holiday"
						data-holiday={c.day}
						aria-label={`Holiday: ${c.holiday}, ${formatDay(c.day)}`}
						style="left:{nameWidth + c.i * dayWidth}px;width:{dayWidth}px"
						data-text={showNumbers ? `${showWeekday ? weekday(c.day) + ' ' : ''}${Number(c.day.slice(8))}` : undefined}></button
					>
				{/snippet}
			</Tooltip>
		{:else}
			<span
				class="day"
				class:off={!c.working}
				class:today={canvasStartN + c.i === todayN}
				aria-hidden="true"
				style="left:{nameWidth + c.i * dayWidth}px;width:{dayWidth}px"
			>
				{#if showNumbers}{#if showWeekday}<small>{weekday(c.day)}</small>{/if}{Number(c.day.slice(8))}{:else if showWeeks && c.weekStart}<small class="wk">{Number(c.day.slice(8))}</small>{/if}
			</span>
		{/if}
	{/each}
</div>

<style>
	.labels,
	.days {
		position: relative;
		height: 22px;
	}
	.days {
		height: 26px;
	}
	.month {
		position: absolute;
		top: 2px;
		box-sizing: border-box;
		height: 20px;
		padding-left: 4px;
		overflow: hidden;
		font-size: 12px;
		font-weight: 600;
		color: var(--text-strong);
		white-space: nowrap;
		border-left: 1px solid var(--border);
	}
	.day {
		position: absolute;
		top: 0;
		height: 26px;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-2);
		font: inherit;
		font-size: 12px;
		line-height: 26px;
		text-align: center;
		overflow: hidden;
		white-space: nowrap;
	}
	.day small {
		margin-right: 2px;
		font-size: 12px;
	}
	.day.off {
		background: var(--surface-2);
	}
	/* The day's letters and number are drawn from data-text: the button's text is its label (label in name). */
	.day.holiday::after {
		content: attr(data-text);
	}
	.day.holiday {
		background: repeating-linear-gradient(135deg, var(--surface-3) 0 3px, var(--surface-2) 3px 6px);
		color: var(--warning);
		cursor: help;
	}
	/* Today is marked here, in the header, so no label covers the first row. */
	.day.today {
		background: var(--text-strong);
		color: var(--bg);
		font-weight: 700;
		border-radius: 4px;
	}
	.wk {
		position: absolute;
		left: 1px;
	}
</style>
