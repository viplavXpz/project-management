<script lang="ts">
	/**
	 * DatePicker: choose one calendar day (Bits UI Calendar in a popover).
	 *
	 * The value is a plain studio day, `YYYY-MM-DD` (IST, like every date in the app), or '' for
	 * none. It is never a `Date` and never shifted by the browser's time zone. "Today" is the
	 * studio's today (`istToday`), whatever zone the device is in.
	 *
	 * The button shows the chosen day in words. Choose with the mouse or finger, or with the
	 * keyboard: arrows move by day and week, PageUp/PageDown by month, Home/End to the week's
	 * ends, Enter picks, Escape closes. Weeks start on Monday. There is no typing field: for a
	 * date the person already knows by heart, the "Today" and arrow keys are enough, and a
	 * segmented text field is hard to use on a phone.
	 *
	 * ```svelte
	 * <DatePicker bind:value={due} label="Due date" min={istToday()} />
	 * ```
	 *
	 * `label` names the button for assistive tech ("Due date, Fri 12 Dec 2026"); show the same
	 * words as a visible label next to it. With `name` it submits `YYYY-MM-DD` in a plain form.
	 */
	import { Calendar, Popover } from 'bits-ui';
	import { CalendarDate, parseDate } from '@internationalized/date';
	import { formatDay, istToday } from '$lib/format';
	import Icon from './Icon.svelte';
	import { CALENDAR, CHEVRON_LEFT, CHEVRON_RIGHT } from './icons';
	import { plusWeek } from './date-picker';

	let {
		value = $bindable(''),
		label,
		id,
		name,
		min,
		max,
		placeholder = 'Choose a date',
		clearable = false,
		disabled = false,
		invalid = false,
		describedBy,
		look = 'field',
		text: shown,
		today: ownToday,
		testid,
		holidays = [],
		onValueChange
	}: {
		/** The chosen day, `YYYY-MM-DD`, or ''. Bind it. */
		value?: string;
		/** What the date is ("Due date"). Required: it names the button. */
		label: string;
		id?: string;
		/** Submits the day with a surrounding form. */
		name?: string;
		/** Earliest allowed day, `YYYY-MM-DD`. */
		min?: string;
		/** Latest allowed day, `YYYY-MM-DD`. */
		max?: string;
		/** Shown while no day is chosen. */
		placeholder?: string;
		/** Adds a "Clear" button. */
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
		/** `data-testid` of the button. */
		testid?: string;
		/** Studio holidays, `YYYY-MM-DD`: hatched as on the Schedule (they stay choosable). */
		holidays?: readonly string[];
		onValueChange?: (value: string) => void;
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
	const selected = $derived(toDate(value));
	const minDate = $derived(toDate(min));
	const maxDate = $derived(toDate(max));
	const todayAllowed = $derived((!min || today >= min) && (!max || today <= max));
	const nextWeek = $derived(plusWeek(today, min, max));

	function choose(day: string) {
		value = day;
		onValueChange?.(day);
		open = false;
	}
</script>

<Popover.Root bind:open>
	<Popover.Trigger {id} {disabled} class={look === 'inline' ? 'ui-inline' : 'ui-field'} aria-label="{label}, {shown || (value ? formatDay(value) : placeholder || 'no date chosen')}" aria-invalid={invalid ? 'true' : undefined} aria-describedby={describedBy} title={look === 'field' ? shown || (value ? formatDay(value) : undefined) : undefined} data-testid={testid} data-value={value || undefined}>
		<span class="ui-value" class:ui-placeholder={!value}>{shown || (value ? formatDay(value) : placeholder)}</span>
		{#if look === 'field'}<span class="ui-chevron"><Icon path={CALENDAR} /></span>{/if}
	</Popover.Trigger>
	{#if name}<input type="hidden" {name} {value} />{/if}
	<Popover.Portal>
		<Popover.Content class="ui-panel ui-popover flush" role="dialog" aria-label={label} sideOffset={4} align="start" collisionPadding={8} onOpenAutoFocus={focusDay}>
			<Calendar.Root
				type="single"
				value={selected}
				onValueChange={(v) => choose(v ? v.toString() : '')}
				placeholder={selected ?? toDate(todayAllowed ? today : (min ?? today))}
				minValue={minDate}
				maxValue={maxDate}
				locale="en-IN"
				weekStartsOn={1}
				weekdayFormat="short"
				fixedWeeks
				preventDeselect
				initialFocus
				calendarLabel={label}
				class="ui-cal"
			>
				{#snippet children({ months, weekdays })}
					<Calendar.Header class="ui-cal__head">
						<Calendar.PrevButton class="ui-cal__nav"><Icon path={CHEVRON_LEFT} /></Calendar.PrevButton>
						<Calendar.Heading class="ui-cal__heading" />
						<Calendar.NextButton class="ui-cal__nav"><Icon path={CHEVRON_RIGHT} /></Calendar.NextButton>
					</Calendar.Header>
					{#each months as month (month.value.toString())}
						<Calendar.Grid class="ui-cal__grid">
							<Calendar.GridHead>
								<Calendar.GridRow>
									{#each weekdays as weekday (weekday)}
										<Calendar.HeadCell>{weekday}</Calendar.HeadCell>
									{/each}
								</Calendar.GridRow>
							</Calendar.GridHead>
							<Calendar.GridBody>
								{#each month.weeks as week, w (w)}
									<Calendar.GridRow>
										{#each week as date (date.toString())}
											<Calendar.Cell {date} month={month.value}>
												<Calendar.Day
													class="ui-cal__day"
													data-ist-today={date.toString() === today ? '' : undefined}
													data-holiday={holidays.includes(date.toString()) ? '' : undefined}
													title={holidays.includes(date.toString()) ? 'Studio holiday' : undefined}
												/>
											</Calendar.Cell>
										{/each}
									</Calendar.GridRow>
								{/each}
							</Calendar.GridBody>
						</Calendar.Grid>
					{/each}
				{/snippet}
			</Calendar.Root>
			<div class="ui-cal__foot">
				<button type="button" class="btn quiet small" disabled={!todayAllowed} onclick={() => choose(today)}>Today</button>
				<button type="button" class="btn quiet small" disabled={!nextWeek} onclick={() => nextWeek && choose(nextWeek)}>+1 week</button>
				{#if clearable && value}
					<button type="button" class="btn quiet small" onclick={() => choose('')}>Clear</button>
				{/if}
			</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>
