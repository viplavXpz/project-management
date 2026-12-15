<script lang="ts">
	/**
	 * What a status asks for beyond its name: the day to follow up (and a time), the meeting's day
	 * and time, the reason it is not going ahead. The rules are the lead's page's own
	 * (`status-picker.ts`: `buildStatusBody`), so a cell and a bulk edit refuse exactly what the
	 * page refuses. Shared by the Status cell (in a dialog) and the bulk bar (in its panel).
	 */
	import { timeOptions } from '$lib/admin/hours';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { repZone } from '$lib/sales/rep-zone';
	import { EMPTY_INPUT, MISSING_TEXT, buildStatusBody, followUpChips, reasonNeeded, type StatusInput } from '../status-picker';
	import type { SetStatusBody, StatusDef } from '../types';
	import KeepNextAction from '../KeepNextAction.svelte';
	import NextActionFields from '../NextActionFields.svelte';
	import type { NextActionFields as NextFields } from '../next-action';

	let { def, from = '', lostReasons = [], today, submitLabel = 'Save', onsubmit, oncancel, person = null, waitingOptions = [] }: {
		/** One lead (the cell): its next action is offered to keep or remove (CRM feedback, 14 Dec). */
		person?: NextFields | null;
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

	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	let missing = $state('');
	const chips = $derived(followUpChips(today));
	const times = $derived(timeOptions([input.followUpTime, input.meetingTime].filter(Boolean)));
	const needsReason = $derived(def.lane === 'closed' && reasonNeeded(from, def));

	function submit(e: Event) {
		e.preventDefault();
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
		<div class="row" role="group" aria-label="Follow up">
			<span class="label">Follow up</span>
			<div class="line">
				{#each chips as c (c.label)}
					<button type="button" class="btn quiet" aria-pressed={input.followUpOn === c.date} onclick={() => (input.followUpOn = c.date)}>{c.label}</button>
				{/each}
				<DatePicker bind:value={input.followUpOn} label="Follow-up day" min={today} {today} placeholder="Pick" />
				<div class="time"><Select bind:value={input.followUpTime} label="Follow-up time" placeholder="Any time" options={times} /></div>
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
				<input class="input" placeholder="Remarks" aria-label="Meeting remarks" bind:value={input.meetingRemarks} />
			</div>
		</div>
	{/if}
	{#if needsReason}
		<div class="row">
			<span class="label" id="why-label">Why it is not going ahead</span>
			{#if lostReasons.length}
				<div class="time wide"><Select bind:value={input.reason} label="Why it is not going ahead" placeholder="Choose a reason" options={lostReasons.map((r) => ({ value: r, label: r }))} /></div>
			{:else}
				<input class="input" aria-labelledby="why-label" bind:value={input.reason} maxlength="200" />
			{/if}
		</div>
	{/if}
	{#if missing}<p class="missing" role="alert">{missing}</p>{/if}
	<div class="actions">
		<button type="button" class="btn quiet" onclick={oncancel}>Cancel</button>
		<button type="submit" class="btn" data-testid="status-form-save">{submitLabel}</button>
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
	.time.wide {
		width: min(100%, 18rem);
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
