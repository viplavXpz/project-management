<script lang="ts">
	/**
	 * The Next action cell's editor (17 Dec: the lead page's Set next action, in the table): the
	 * day (with Tomorrow, 3 days, Next week) and an optional time, what to do and what we are
	 * waiting for, saved together. "Remove the next action" clears it. A status that needs a date
	 * refuses to lose it (the server's sentence is shown). What to do and what we wait for are only
	 * sent when they change, so moving the day of a closed lead still works as before.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { followUpChips } from '../status-picker';
	import NextActionGroup from '../NextActionGroup.svelte';
	import type { NextAction } from '../next-action';
	import { loadStatuses } from '../statuses';
	import { nextActionValue, type FollowUpValue, type PersonRow } from './columns';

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
	// svelte-ignore state_referenced_locally
	let action = $state<NextAction>(row.follow_up_action === 'email' || row.follow_up_action === 'whatsapp' ? row.follow_up_action : 'call');
	// svelte-ignore state_referenced_locally
	let waitingFor = $state(row.waiting_for ?? '');
	let options = $state<string[]>([]);
	const chips = $derived(followUpChips(today));

	$effect(() => {
		void loadStatuses(fetch)
			.then((s) => (options = s.waiting_for ?? []))
			.catch(() => {});
	});

	function save(value: FollowUpValue | null) {
		open = false;
		if (value === null) return editor.cancel();
		editor.save(value, 'stay');
	}
</script>

<Dialog
	bind:open
	title="Next action for {row.name}"
	description="What to do next, and when."
	onOpenChange={(o) => {
		if (!o) editor.cancel();
	}}
>
	<form
		class="ui-form"
		novalidate
		onsubmit={(e) => {
			e.preventDefault();
			save(nextActionValue(row, { day, time, action, waitingFor }));
		}}
		data-testid="follow-up-form"
	>
		<NextActionGroup bind:day bind:time bind:action bind:waitingFor {options} {today} {chips} />
		<div class="ui-dialog__actions">
			{#if row.follow_up_on}
				<button type="button" class="btn text remove" onclick={() => save({ follow_up_on: null, follow_up_time: null })} data-testid="follow-up-remove">Remove the next action</button>
			{/if}
			<button type="button" class="btn quiet" onclick={() => editor.cancel()}>Cancel</button>
			<button type="submit" class="btn" data-testid="follow-up-save">Save</button>
		</div>
	</form>
</Dialog>

<style>
	/* Remove stands apart, at the start of the row (on a phone it goes last, under the rest). */
	.remove {
		margin-right: auto;
	}
	@media (max-width: 767px) {
		.remove {
			margin-right: 0;
		}
	}
</style>
