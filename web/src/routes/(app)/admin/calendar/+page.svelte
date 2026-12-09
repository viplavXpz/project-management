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
	import { createQueue } from '$lib/ui/queue';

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

	// Every change is saved by itself, one after another. The page keeps its own copy: it is what
	// the person sees, and each save sends the copy as it is when its turn comes.
	let weekdays = $state<number[]>(untrack(() => [...data.calendar.weekdays]));
	let dayStart = $state(untrack(() => data.calendar.day_start.slice(0, 5)));
	let dayEnd = $state(untrack(() => data.calendar.day_end.slice(0, 5)));
	let holidays = $state(untrack(() => data.calendar.holidays.map((h) => ({ ...h }))));
	let newDate = $state('');
	let newName = $state('');
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();
	const queue = createQueue();

	const snapshot = (): Calendar => ({
		weekdays: [...weekdays].sort(),
		day_start: dayStart,
		day_end: dayEnd,
		holidays: holidays.map((h) => ({ ...h }))
	});
	function apply(c: Calendar) {
		weekdays = [...c.weekdays];
		dayStart = c.day_start;
		dayEnd = c.day_end;
		holidays = c.holidays.map((h) => ({ ...h }));
	}
	const put = (c: Calendar) => sendJson(fetch, 'PUT', '/api/admin/calendar', c);

	/** Save what is on screen; Undo puts back what was there before this change. */
	function save(before: Calendar, done: string, onOk?: () => void) {
		return queue(async () => {
			message = '';
			const result = await mutator.run(() => put(snapshot()), {
				done,
				onOk,
				invalidate: false,
				undo: async () => {
					const res = await put(before);
					if (res.ok) apply(before);
					return res;
				}
			});
			message = messageOf(result);
			if (result.status === 'error') {
				apply(before);
				attempt++;
			}
		});
	}

	function toggle(day: number, on: boolean) {
		const before = snapshot();
		weekdays = on ? [...weekdays, day].sort() : weekdays.filter((d) => d !== day);
		void save(before, 'Working days saved');
	}

	const times = $derived(timeOptions([dayStart, dayEnd]));
	function setHours(which: 'start' | 'end', value: string) {
		if (!value || value === (which === 'start' ? dayStart : dayEnd)) return;
		const before = snapshot();
		if (which === 'start') dayStart = value;
		else dayEnd = value;
		void save(before, 'Working hours saved');
	}

	function addHoliday(event: SubmitEvent) {
		event.preventDefault();
		if (!newDate || !newName.trim()) return;
		const before = snapshot();
		const added = { date: newDate, name: newName.trim() };
		holidays = [...holidays.filter((h) => h.date !== added.date), added].sort((a, b) => a.date.localeCompare(b.date));
		void save(before, `${added.name} added`, () => {
			newDate = '';
			newName = '';
		});
	}

	function removeHoliday(h: { date: string; name: string }) {
		const before = snapshot();
		holidays = holidays.filter((x) => x.date !== h.date);
		void save(before, `${h.name} removed`);
	}
</script>

<svelte:head>
	<title>Studio calendar · Xperienz</title>
</svelte:head>

<PageHeader title="Studio calendar" meta="Used to warn about dates on a day off. Times are studio time (IST). A date a client agreed never moves." />

<FormMessage {message} {attempt} />

<section class="block" aria-labelledby="days">
	<h2 id="days" class="label">Working days</h2>
	<div class="days">
		{#each DAYS as [n, label] (n)}
			<label class="check">
				<input type="checkbox" checked={weekdays.includes(n)} onchange={(e) => toggle(n, e.currentTarget.checked)} />
				{label}
			</label>
		{/each}
	</div>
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
			date={rowDay(h.date)}
			menu={[{ label: 'Remove', danger: true, onselect: () => removeHoliday(h) }]}
			testid="holiday-row"
		/>
	{/each}
</List>

<form class="add ui-form" onsubmit={addHoliday} novalidate aria-label="Add a holiday">
	<Field label="Holiday date" width="full">
		{#snippet children(a)}<DatePicker bind:value={newDate} label="Holiday date" {...a.kit} />{/snippet}
	</Field>
	<Field label="Holiday name" width="full">
		{#snippet children(a)}<input class="input" type="text" bind:value={newName} {...a.input} />{/snippet}
	</Field>
	<button type="submit" class="btn quiet" aria-disabled={!newDate || !newName.trim() ? 'true' : undefined}>Add holiday</button>
</form>

<style>
	.block {
		margin-bottom: var(--space-6);
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.days {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		cursor: pointer;
		color: var(--text-strong);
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
