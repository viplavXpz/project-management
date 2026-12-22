<script lang="ts">
	/**
	 * DateRangePicker: choose a first and a last calendar day (Bits UI Range Calendar in a popover).
	 * For a delivery window, a booking, a report period.
	 *
	 * The value is `{ start, end }`, each a plain studio day `YYYY-MM-DD` (IST) or '' for none. The
	 * range includes both days. Choose the first day, then the last (a second press on the same
	 * day makes a one-day range); the popover closes when both are set. Keyboard and "Today"
	 * work as in `DatePicker`. Weeks start on Monday. It opens on the month of the last day (the
	 * recent end of a report period), and the chosen days read as one band.
	 *
	 * ```svelte
	 * <DateRangePicker bind:value={window} label="Delivery window" />
	 * ```
	 *
	 * `label` names the button for assistive tech; show the same words as a visible label.
	 * With `name` it submits two fields, `<name>_start` and `<name>_end`.
	 */
	import { Popover, RangeCalendar } from 'bits-ui';
	import { CalendarDate, parseDate } from '@internationalized/date';
	import { formatDay, istToday } from '$lib/format';
	import Icon from './Icon.svelte';
	import { CALENDAR, CHEVRON_LEFT, CHEVRON_RIGHT } from './icons';
	import type { DayRange } from './types';

	let {
		value = $bindable({ start: '', end: '' }),
		label,
		id,
		name,
		min,
		max,
		placeholder = 'Choose dates',
		clearable = false,
		disabled = false,
		invalid = false,
		describedBy,
		look = 'field',
		text: shown,
		today: ownToday,
		onclose,
		onValueChange
	}: {
		/** The chosen days, `YYYY-MM-DD` each, '' when not chosen. Bind it. */
		value?: DayRange;
		/** What the range is ("Delivery window"). Required: it names the button. */
		label: string;
		id?: string;
		name?: string;
		min?: string;
		max?: string;
		placeholder?: string;
		clearable?: boolean;
		disabled?: boolean;
		invalid?: boolean;
		describedBy?: string;
		/** `inline`: plain text with a dotted line on hover, for `InlineEdit`. */
		look?: 'field' | 'inline';
		/** The words on the button instead of the full date. */
		text?: string;
		/** "Today" when it is not the studio's (a sales rep's own day in their zone), `YYYY-MM-DD`. */
		today?: string;
		/** The popover closed, whether or not both days were chosen. */
		onclose?: () => void;
		onValueChange?: (value: DayRange) => void;
	} = $props();

	function toDate(day: string | undefined): CalendarDate | undefined {
		if (!day || !/^\d{4}-\d{2}-\d{2}$/.test(day)) return undefined;
		try {
			return parseDate(day);
		} catch {
			return undefined;
		}
	}

	let open = $state(false);
	/** A start chosen whose end is not yet: kept here so a new `value` from outside (a fresh preview) does not clear it. */
	let pending = $state<DayRange | null>(null);

	/** Focus goes to the day the arrow keys start from (chosen day, else today), not the "previous month" button. */
	function focusDay(event: Event) {
		event.preventDefault();
		const content = (event.currentTarget ?? null) as HTMLElement | null;
		requestAnimationFrame(() => {
			const day = document.querySelector<HTMLElement>('[role="dialog"] .ui-cal__day[tabindex="0"]');
			(day ?? content)?.focus();
		});
	}
	const today = $derived(ownToday ?? istToday());
	const start = $derived(toDate((pending ?? value).start));
	const end = $derived(toDate((pending ?? value).end));
	const minDate = $derived(toDate(min));
	const maxDate = $derived(toDate(max));
	const text = $derived(
		value.start && value.end
			? value.start === value.end
				? formatDay(value.start)
				: `${formatDay(value.start)} to ${formatDay(value.end)}`
			: value.start
				? `${formatDay(value.start)} to …`
				: ''
	);

	function set(next: DayRange) {
		value = next;
		onValueChange?.(next);
	}
</script>

<Popover.Root
	bind:open
	onOpenChange={(o) => {
		if (!o) {
			pending = null;
			onclose?.();
		}
	}}
>
	<Popover.Trigger {id} {disabled} class={look === 'inline' ? 'ui-inline' : 'ui-field'} aria-label="{label}, {shown || text || placeholder || 'no dates chosen'}" aria-invalid={invalid ? 'true' : undefined} aria-describedby={describedBy}>
		<span class="ui-value" class:ui-placeholder={!text} title={look === 'field' ? shown || text : undefined}>{shown || text || placeholder}</span>
		{#if look === 'field'}<span class="ui-chevron"><Icon path={CALENDAR} /></span>{/if}
	</Popover.Trigger>
	{#if name}
		<input type="hidden" name="{name}_start" value={value.start} />
		<input type="hidden" name="{name}_end" value={value.end} />
	{/if}
	<Popover.Portal>
		<Popover.Content class="ui-panel ui-popover flush" role="dialog" aria-label={label} sideOffset={4} align="start" collisionPadding={8} onOpenAutoFocus={focusDay}>
			<RangeCalendar.Root
				value={{ start, end }}
				onValueChange={(v) => {
					const next = { start: v.start?.toString() ?? '', end: v.end?.toString() ?? '' };
					pending = next.start && !next.end ? next : null;
					set(next);
					if (next.start && next.end) open = false;
				}}
				placeholder={end ?? start ?? toDate(today)}
				minValue={minDate}
				maxValue={maxDate}
				locale="en-IN"
				weekStartsOn={1}
				weekdayFormat="short"
				fixedWeeks
				calendarLabel={label}
				class="ui-cal ui-cal--range"
			>
				{#snippet children({ months, weekdays })}
					<RangeCalendar.Header class="ui-cal__head">
						<RangeCalendar.PrevButton class="ui-cal__nav"><Icon path={CHEVRON_LEFT} /></RangeCalendar.PrevButton>
						<RangeCalendar.Heading class="ui-cal__heading" />
						<RangeCalendar.NextButton class="ui-cal__nav"><Icon path={CHEVRON_RIGHT} /></RangeCalendar.NextButton>
					</RangeCalendar.Header>
					{#each months as month (month.value.toString())}
						<RangeCalendar.Grid class="ui-cal__grid">
							<RangeCalendar.GridHead>
								<RangeCalendar.GridRow>
									{#each weekdays as weekday (weekday)}
										<RangeCalendar.HeadCell>{weekday}</RangeCalendar.HeadCell>
									{/each}
								</RangeCalendar.GridRow>
							</RangeCalendar.GridHead>
							<RangeCalendar.GridBody>
								{#each month.weeks as week, w (w)}
									<RangeCalendar.GridRow>
										{#each week as date (date.toString())}
											<RangeCalendar.Cell {date} month={month.value}>
												<RangeCalendar.Day class="ui-cal__day" data-ist-today={date.toString() === today ? '' : undefined} />
											</RangeCalendar.Cell>
										{/each}
									</RangeCalendar.GridRow>
								{/each}
							</RangeCalendar.GridBody>
						</RangeCalendar.Grid>
					{/each}
				{/snippet}
			</RangeCalendar.Root>
			{#if clearable && (value.start || value.end)}
				<div class="ui-cal__foot">
					<button type="button" class="btn quiet" onclick={() => set({ start: '', end: '' })}>Clear</button>
				</div>
			{/if}
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>
