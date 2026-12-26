<script lang="ts">
	/**
	 * What a status asks for beyond its name: the next action's day (and a time), the meeting's day
	 * and time, the reason it is not going ahead. The rules are the lead's page's own
	 * (`status-picker.ts`: `buildStatusBody`), so a cell and a bulk edit refuse exactly what the
	 * page refuses. Shared by the Status cell (in a dialog) and the bulk bar (in its panel).
	 */
	import { timeOptions } from '$lib/admin/hours';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { repZone } from '$lib/sales/rep-zone';
	import { EMPTY_INPUT, MISSING_TEXT, buildStatusBody, followUpChips, type StatusInput } from '../status-picker';
	import { meetingBookedPick } from '../outcome';
	import type { SetStatusBody, StatusDef } from '../types';
	import KeepNextAction from '../KeepNextAction.svelte';
	import NextActionFields from '../NextActionFields.svelte';
	import type { NextActionFields as NextFields } from '../next-action';

	let { def, from = '', lostReasons = [], today, submitLabel = 'Save', onsubmit, oncancel, person = null, waitingOptions = [], inDialog = false }: {
		/** In a dialog (the Status cell): the dialog's action row, stuck to the phone sheet's foot. */
		inDialog?: boolean;
		/** One lead (the cell): its next action is offered to keep or remove (CRM feedback, 14 Dec).
		 *  With its booked meeting (`meeting_id`), a status that is not a meeting is refused until
		 *  the meeting is cancelled on the meeting line (round 7, 1.6). */
		person?: (NextFields & { meeting_id?: string | null; meeting_at?: string | null }) | null;
		/** The studio's "Waiting for" list. */
		waitingOptions?: string[];
		def: StatusDef;
		/** The status the person is on now (leaving a meeting for a closed status needs a reason). */
		from?: string;
		lostReasons?: string[];
		today: string;
		submitLabel?: string;
		onsubmit: (body: SetStatusBody) => void;
		oncancel: () => void;
	} = $props();
	const uid = $props.id();

	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	let missing = $state('');
	const chips = $derived(followUpChips(today));
	const times = $derived(timeOptions([input.followUpTime, input.meetingTime].filter(Boolean)));
	/** A meeting booked on the calendar keeps the lead at a meeting status: the client's
	 *  invitation would stay live (round 7, 1.6). Save stays off, with the reason. */
	const booked = $derived(person ? meetingBookedPick(person.meeting_id, person.meeting_at, def, repZone.zone) : null);

	function submit(e: Event) {
		e.preventDefault();
		if (booked) return;
		const built = buildStatusBody(def, input, from, repZone.zone);
		if (!built.ok) {
			missing = MISSING_TEXT[built.error];
			return;
		}
		onsubmit(built.body);
	}
</script>

<form class="form" onsubmit={submit} novalidate data-testid="status-form">
	{#if def.needs_follow_up}
		<div class="row" role="group" aria-label="Next action">
			<span class="label">Next action</span>
			<div class="line">
				{#each chips as c (c.label)}
					<button type="button" class="btn quiet choice" aria-pressed={input.followUpOn === c.date} onclick={() => (input.followUpOn = c.date)}>{c.label}</button>
				{/each}
				<DatePicker bind:value={input.followUpOn} label="Next action day" min={today} {today} placeholder="Pick" />
				<div class="time"><Select bind:value={input.followUpTime} label="Next action time" placeholder="Any time" options={times} /></div>
			</div>
		</div>
		<NextActionFields bind:action={input.action} bind:waitingFor={input.waitingFor} options={waitingOptions} />
	{:else if person}
		<KeepNextAction {person} closed={def.lane === 'closed'} bind:keep={input.keepNext} />
	{/if}
	{#if def.lane === 'meeting'}
		<div class="row" role="group" aria-label="Meeting">
			<span class="label">Meeting</span>
			<div class="line">
				<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} {today} placeholder="Pick day" />
				<div class="time"><Select bind:value={input.meetingTime} label="Meeting time" placeholder="Time" options={times} /></div>
				<input class="input" placeholder="Meeting notes" aria-label="Meeting notes (studio only)" aria-describedby="{uid}-remarks" bind:value={input.meetingRemarks} />
			</div>
			<!-- No invitation goes from here (the table, the bulk change): the words stay with the studio
			     (round 5, 8.3; round 3, priv no. 1 said the client read them, which was untrue here). -->
			<p class="hint" id="{uid}-remarks" data-testid="remarks-hint">Meeting notes (studio only): not sent to the client.</p>
		</div>
	{/if}
	{#if booked}<p class="missing" role="alert" id="{uid}-booked" data-testid="status-form-booked">{booked}</p>{:else if missing}<p class="missing" role="alert">{missing}</p>{/if}
	<div class={inDialog ? 'ui-dialog__actions' : 'actions'}>
		<button type="button" class="btn quiet" onclick={oncancel}>Cancel</button>
		<button type="submit" class="btn" aria-disabled={booked ? 'true' : undefined} aria-describedby={booked ? `${uid}-booked` : undefined} data-testid="status-form-save">{submitLabel}</button>
	</div>
</form>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
	}
	.row {
		display: grid;
		gap: var(--space-1);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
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
	.hint {
		margin: 0;
		font: var(--t-tiny);
		font-weight: 400;
		color: var(--text-2);
	}
	.missing {
		margin: 0;
		color: var(--danger);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
