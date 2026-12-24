<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import SaveBar from '$lib/ui/SaveBar.svelte';

	let { data } = $props();

	const DAYS = [
		[1, 'Monday'],
		[2, 'Tuesday'],
		[3, 'Wednesday'],
		[4, 'Thursday'],
		[5, 'Friday'],
		[6, 'Saturday'],
		[7, 'Sunday']
	] as const;

	interface Calendar {
		weekdays: number[];
		day_start: string;
		day_end: string;
		holidays: { date: string; name: string }[];
	}

	// Changes are kept on the page until the person presses Save (one Save on every settings page);
	// the bar says "Nothing has changed" until something has.
	let weekdays = $state<number[]>(untrack(() => [...data.calendar.weekdays]));
	let dayStart = $state(untrack(() => data.calendar.day_start.slice(0, 5)));
	let dayEnd = $state(untrack(() => data.calendar.day_end.slice(0, 5)));
	let holidays = $state(untrack(() => data.calendar.holidays.map((h) => ({ ...h }))));
	let newDate = $state('');
	let newName = $state('');
	let message = $state('');
	let attempt = $state(0);
	let justSaved = $state(false);
	const mutator = createMutator();

	const snapshot = (): Calendar => ({
		weekdays: [...weekdays].sort(),
		day_start: dayStart,
		day_end: dayEnd,
		holidays: holidays.map((h) => ({ ...h }))
	});
	/** What is saved, to tell what has changed. */
	let saved = $state<string>(untrack(() => JSON.stringify(calendarOf(data.calendar))));
	function calendarOf(c: Calendar): Calendar {
		return { weekdays: [...c.weekdays].sort(), day_start: c.day_start.slice(0, 5), day_end: c.day_end.slice(0, 5), holidays: c.holidays.map((h) => ({ ...h })) };
	}
	const dirty = $derived(JSON.stringify(snapshot()) !== saved);
	const put = (c: Calendar) => sendJson(fetch, 'PUT', '/api/admin/calendar', c);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!dirty) return;
		message = '';
		const now = snapshot();
		justSaved = false;
		const result = await mutator.run(() => put(now), {
			done: 'Saved',
			invalidate: false,
			onOk: () => {
				saved = JSON.stringify(now);
				justSaved = true;
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	function toggle(day: number, on: boolean) {
		weekdays = on ? [...weekdays, day].sort() : weekdays.filter((d) => d !== day);
	}

	const times = $derived(timeOptions([dayStart, dayEnd]));
	function setHours(which: 'start' | 'end', value: string) {
		if (!value || value === (which === 'start' ? dayStart : dayEnd)) return;
		if (which === 'start') dayStart = value;
		else dayEnd = value;
	}

	/** The year is said only when it is not this year. */
	const thisYear = istToday().slice(0, 4);
	const holidayDay = (d: string) => (d.slice(0, 4) === thisYear ? rowDay(d) : `${rowDay(d)} ${d.slice(0, 4)}`);

	function addHoliday() {
		if (!newDate || !newName.trim()) return;
		const added = { date: newDate, name: newName.trim() };
		holidays = [...holidays.filter((h) => h.date !== added.date), added].sort((a, b) => a.date.localeCompare(b.date));
		newDate = '';
		newName = '';
	}

	function removeHoliday(h: { date: string; name: string }) {
		holidays = holidays.filter((x) => x.date !== h.date);
	}
</script>

<svelte:head>
	<title>Working days and holidays · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Working days and holidays" meta="Times are studio time (IST)." />

<FormMessage {message} {attempt} />

<form class="page" onsubmit={save} novalidate aria-label="Working days and holidays">
	<section class="block" aria-labelledby="days">
		<h2 id="days" class="label">Working days</h2>
		<div class="checks days">
			{#each DAYS as [n, label] (n)}
				<label class="check day">
					<input type="checkbox" checked={weekdays.includes(n)} onchange={(e) => toggle(n, e.currentTarget.checked)} />
					<span class="long">{label}</span><span class="short" aria-hidden="true">{label.slice(0, 3)}</span>
				</label>
			{/each}
		</div>
		<p class="rule" data-testid="calendar-rule">
			Used to warn about dates on a day off. Changing working days or hours moves the deadlines that are not yet agreed. A date a client agreed never moves.
		</p>
	</section>

	<section class="block hours" aria-label="Working hours">
		<Field label="Day starts" width="date">
			{#snippet children(a)}
				<Select value={dayStart} options={times} onValueChange={(v) => setHours('start', v)} {...a.kit} />
			{/snippet}
		</Field>
		<Field label="Day ends" width="date">
			{#snippet children(a)}
				<Select value={dayEnd} options={times} onValueChange={(v) => setHours('end', v)} {...a.kit} />
			{/snippet}
		</Field>
	</section>

	<List label="Holidays" count={holidays.length}>
		{#snippet empty()}<EmptyState line="No holidays yet." />{/snippet}
		{#each holidays as h (h.date)}
			<ListRow
				name={h.name}
				date={holidayDay(h.date)}
				menu={[{ label: 'Remove', danger: true, onselect: () => removeHoliday(h) }]}
				testid="holiday-row"
			/>
		{/each}
	</List>

	<div class="add ui-form" role="group" aria-label="Add a holiday">
		<Field label="Holiday date" width="full">
			{#snippet children(a)}<DatePicker bind:value={newDate} label="Holiday date" {...a.kit} />{/snippet}
		</Field>
		<Field label="Holiday name" width="full">
			{#snippet children(a)}<input
				class="input"
				type="text"
				bind:value={newName}
				{...a.input}
				onkeydown={(e) => {
					// Enter here adds the holiday; it must not submit (save) the whole page.
					if (e.key === 'Enter') {
						e.preventDefault();
						addHoliday();
					}
				}}
			/>{/snippet}
		</Field>
		<button type="button" class="btn quiet" aria-disabled={!newDate || !newName.trim() ? 'true' : undefined} aria-describedby="add-why" onclick={addHoliday}>Add holiday</button>
		{#if !newDate || !newName.trim()}<p class="why" id="add-why">Choose a date and a name.</p>{/if}
	</div>

	<SaveBar {dirty} busy={mutator.busy} saved={justSaved} />
</form>

<style>
	.page {
		max-width: var(--read);
	}
	.rule {
		margin: var(--space-3) 0 0;
		color: var(--text);
	}
	.why {
		margin: 0;
		color: var(--text-2);
	}
	.short {
		display: none;
	}
	@media (max-width: 767px) {
		/* Seven equal boxes in one row, "Mon" under its tick: single letters (T, T; S, S) could not be
		   told apart and the boxes stacked unevenly (UI audit 23 Dec, 59). */
		.days {
			display: grid;
			grid-template-columns: repeat(7, minmax(0, 1fr));
			gap: var(--space-1);
		}
		.day {
			display: flex;
			flex-direction: column;
			align-items: center;
			justify-content: center;
			gap: var(--space-1);
			min-width: 0;
			min-height: var(--hit);
			margin: 0;
			padding: var(--space-2) 0;
			border: 1px solid var(--border);
			border-radius: var(--radius-input);
			font: var(--t-label);
		}
		.long {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.short {
			display: inline;
		}
	}
	.block {
		margin-bottom: var(--space-6);
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.hours {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
	}
	.hours :global(.fld + .fld) {
		margin-top: 0;
	}
	.add {
		margin-top: var(--space-5);
	}
	.add :global(.fld + .fld) {
		margin-top: 0;
	}
</style>
