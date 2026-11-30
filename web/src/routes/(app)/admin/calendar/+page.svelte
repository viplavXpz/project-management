<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { formatDay } from '$lib/format';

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

	// The form starts from the saved calendar; the person edits their own copy.
	let weekdays = $state<number[]>(untrack(() => [...data.calendar.weekdays]));
	let dayStart = $state(untrack(() => data.calendar.day_start));
	let dayEnd = $state(untrack(() => data.calendar.day_end));
	let holidays = $state(untrack(() => data.calendar.holidays.map((h) => ({ ...h }))));
	let newDate = $state('');
	let newName = $state('');
	const mutator = createMutator();
	let message = $state('');
	let ready = $state(false);
	onMount(() => (ready = true));

	/** The calendar as saved, and as on screen, in one comparable shape. */
	const shape = (c: { weekdays: number[]; day_start: string; day_end: string; holidays: { date: string; name: string }[] }) =>
		JSON.stringify([[...c.weekdays].sort(), c.day_start.slice(0, 5), c.day_end.slice(0, 5), c.holidays.map((h) => [h.date, h.name])]);
	const unsaved = $derived(
		shape(data.calendar) !== shape({ weekdays, day_start: dayStart, day_end: dayEnd, holidays }) ||
			!!newDate ||
			!!newName.trim()
	);

	function toggle(day: number, on: boolean) {
		weekdays = on ? [...weekdays, day].sort() : weekdays.filter((d) => d !== day);
	}

	function addHoliday() {
		if (!newDate || !newName.trim()) return;
		holidays = [...holidays.filter((h) => h.date !== newDate), { date: newDate, name: newName.trim() }].sort(
			(a, b) => a.date.localeCompare(b.date)
		);
		newDate = '';
		newName = '';
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		// A holiday typed but not added yet goes in too, rather than being dropped.
		if (newDate && newName.trim()) addHoliday();
		message = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'PUT', '/api/admin/calendar', {
					weekdays,
					day_start: dayStart,
					day_end: dayEnd,
					holidays
				}),
			{ done: 'Calendar saved. It applies from now on; dates already agreed with clients do not move.' }
		);
		message = messageOf(result);
	}

	/** Enter in a holiday field adds the holiday (instead of saving the form without it). */
	function holidayKey(e: KeyboardEvent) {
		if (e.key !== 'Enter') return;
		e.preventDefault();
		if (newDate && newName.trim()) {
			addHoliday();
			document.getElementById('holiday-date')?.focus();
		}
	}
</script>

<svelte:head>
	<title>Calendar · Xperienz</title>
</svelte:head>

<h1>Working calendar</h1>
<p class="muted">
	Used to warn about dates that fall on a day off. Times are studio time (IST). Changes apply from now on and never move
	a date a client already agreed.
</p>

<form class="card" onsubmit={save} novalidate>
	<fieldset>
		<legend>Working days</legend>
		{#each DAYS as [n, label] (n)}
			<label class="check">
				<input type="checkbox" checked={weekdays.includes(n)} onchange={(e) => toggle(n, e.currentTarget.checked)} />
				{label}
			</label>
		{/each}
	</fieldset>

	<div class="hours">
		<label>Day starts <input class="field" type="time" bind:value={dayStart} /></label>
		<label>Day ends <input class="field" type="time" bind:value={dayEnd} /></label>
	</div>

	<h2>Holidays</h2>
	{#if holidays.length === 0}
		<p class="muted">No holidays added.</p>
	{:else}
		<ul class="holidays">
			{#each holidays as h (h.date)}
				<li>
					<span>{formatDay(h.date)} — {h.name}</span>
					<button type="button" class="btn secondary small" aria-label="Remove {h.name}" onclick={() => (holidays = holidays.filter((x) => x.date !== h.date))}>Remove</button>
				</li>
			{/each}
		</ul>
	{/if}
	<div class="add">
		<label>Holiday date <input id="holiday-date" class="field" type="date" bind:value={newDate} onkeydown={holidayKey} /></label>
		<label>Holiday name <input class="field" type="text" bind:value={newName} onkeydown={holidayKey} /></label>
		<button type="button" class="btn secondary" disabled={!ready || !newDate || !newName.trim()} onclick={addHoliday}>Add holiday</button>
	</div>

	<FormMessage {message} />
	{#if unsaved}
		<p class="hint" data-testid="calendar-unsaved">You have changes that are not saved yet. Save the calendar to keep them.</p>
	{/if}
	<p><button class="btn" type="submit" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined}>Save calendar</button></p>
</form>

<style>
	form {
		max-width: 40rem;
		display: grid;
		gap: var(--space-3);
	}
	fieldset {
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
	}
	.check {
		display: inline-flex;
		gap: var(--space-2);
		align-items: center;
		min-height: 44px;
		cursor: pointer;
	}
	.hours,
	.add {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
		align-items: end;
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
	.check {
		color: var(--text);
		font-size: 1rem;
	}
	.holidays {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-2);
	}
	.holidays li {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-3);
	}
	.small {
		min-height: 44px;
		padding: 0 var(--space-4);
	}
</style>
