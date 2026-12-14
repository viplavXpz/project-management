<script lang="ts">
	/**
	 * The Follow-up cell's editor: a day (with Tomorrow, 3 days, Next week) and an optional time,
	 * saved together; "Remove the date" clears both. A status that needs a date refuses to lose it
	 * (the server's sentence is shown).
	 */
	import { timeOptions } from '$lib/admin/hours';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { followUpChips } from '../status-picker';
	import type { FollowUpValue, PersonRow } from './columns';

	let { row, today, editor }: {
		row: PersonRow;
		today: string;
		editor: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	let open = $state(true);
	// Only ever drawn as an open editor: the table mounts it for one cell of one row
	// (`{#if active && sel.editing}` inside rows keyed by id), so the row's value when it opened
	// is the form's starting value on purpose.
	// svelte-ignore state_referenced_locally
	let day = $state(row.follow_up_on ?? '');
	// svelte-ignore state_referenced_locally
	let time = $state((row.follow_up_time ?? '').slice(0, 5));
	const times = $derived(timeOptions(time ? [time] : []));
	const chips = $derived(followUpChips(today));

	function save(value: FollowUpValue) {
		open = false;
		if ((value.follow_up_on ?? null) === (row.follow_up_on ?? null) && (value.follow_up_time ?? null) === ((row.follow_up_time ?? '').slice(0, 5) || null)) return editor.cancel();
		editor.save(value, 'stay');
	}
</script>

<Dialog
	bind:open
	title="Follow-up for {row.name}"
	description="The day to call again, and the time if it matters."
	onOpenChange={(o) => {
		if (!o) editor.cancel();
	}}
>
	<form
		class="form"
		onsubmit={(e) => {
			e.preventDefault();
			save({ follow_up_on: day || null, follow_up_time: day && time ? time : null });
		}}
		data-testid="follow-up-form"
	>
		<div class="line">
			{#each chips as c (c.label)}
				<button type="button" class="btn quiet" aria-pressed={day === c.date} onclick={() => (day = c.date)}>{c.label}</button>
			{/each}
			<DatePicker bind:value={day} label="Follow-up day" min={today} {today} placeholder="Pick" />
			<div class="time"><Select bind:value={time} label="Follow-up time" placeholder="Any time" options={times} /></div>
		</div>
		<div class="actions">
			<button type="button" class="btn quiet" onclick={() => save({ follow_up_on: null, follow_up_time: null })} data-testid="follow-up-remove">Remove the date</button>
			<span class="spacer"></span>
			<button type="button" class="btn quiet" onclick={() => editor.cancel()}>Cancel</button>
			<button type="submit" class="btn" data-testid="follow-up-save">Save</button>
		</div>
	</form>
</Dialog>

<style>
	.form {
		display: grid;
		gap: var(--space-4);
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.time {
		width: 9rem;
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		align-items: center;
	}
	.spacer {
		flex: 1;
	}
</style>
