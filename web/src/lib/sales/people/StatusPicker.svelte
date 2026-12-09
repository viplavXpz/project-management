<script lang="ts">
	/**
	 * Choose a person's status (design §6.2): the quick buttons, "More", the follow-up shortcuts,
	 * the meeting time and the reason, each shown only when the status needs it. Owner: lane A.
	 *
	 * Without `draft` it saves by itself (`POST /api/sales/people/{id}/status`) and tells `onsaved`.
	 * With `draft` (the wrap-up card) it sends nothing: it hands over the request it would make, or
	 * null while something is missing.
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import BookMeeting from '../google/BookMeeting.svelte';
	import OnboardFor from '../lead/OnboardFor.svelte';
	import { ONBOARD_TEXT, statusChoice } from '../lead/onboard';
	import { repZone, zonedToday } from '../rep-zone';
	import { PEOPLE_MESSAGES } from './messages';
	import { loadStatuses } from './statuses';
	import {
		EMPTY_INPUT,
		MISSING_TEXT,
		bookedMeeting,
		buildStatusBody,
		followUpChips,
		moreStatuses,
		quickStatuses,
		reasonNeeded,
		type StatusInput
	} from './status-picker';
	import type { SetStatusBody, StatusDef, StatusesResponse } from './types';

	let { personId, current, companyId = null, onsaved, onboarded, draft, zone: ownZone }: {
		personId: string;
		/** The person's status code now. */
		current: string;
		/** The person's company: "Company onboarded" onboards it instead of setting the status. */
		companyId?: string | null;
		onsaved?: () => void;
		/** The company was onboarded from here (the person is now at Company onboarded). */
		onboarded?: () => void;
		draft?: (body: SetStatusBody | null) => void;
		/** The zone a typed time is read in: the rep's own (`repZone`) unless given. */
		zone?: string;
	} = $props();
	const zone = $derived(ownZone ?? repZone.zone);

	const mutator = useMutator();
	let loaded = $state<StatusesResponse | null>(null);
	let failed = $state(false);
	let chosen = $state<StatusDef | null>(null);
	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	let error = $state('');
	// The rep's own today: the shortcuts and the earliest day count from it (review P10).
	const today = $derived(zonedToday(zone));

	onMount(async () => {
		try {
			loaded = await loadStatuses(fetch);
		} catch {
			failed = true;
		}
	});

	const defs = $derived(loaded?.statuses ?? []);
	const quick = $derived(quickStatuses(defs));
	const more = $derived(moreStatuses(defs).filter((d) => !quick.some((q) => q.code === d.code)));
	const reasons = $derived(loaded?.lost_reasons ?? []);
	const needsDetail = $derived(
		chosen !== null &&
			(chosen.needs_follow_up || chosen.lane === 'meeting' || (chosen.lane === 'closed' && reasonNeeded(current, chosen)))
	);

	function built() {
		return chosen ? buildStatusBody(chosen, input, current, zone) : null;
	}

	// "Company onboarded" makes the client and the project: it opens onboarding (review P4).
	let onboarding = $state<string | null>(null);

	function pick(def: StatusDef) {
		const choice = statusChoice(def.code, companyId);
		if (choice !== 'status') {
			chosen = null;
			error = choice === 'no_company' ? ONBOARD_TEXT.no_company : '';
			if (choice === 'onboard') onboarding = companyId;
			return;
		}
		chosen = def;
		input = { ...EMPTY_INPUT };
		error = '';
		if (draft) {
			const b = built();
			draft(b && b.ok ? b.body : null);
			return;
		}
		const b = built();
		if (b && b.ok) void save();
	}

	// In the wrap-up the card is told after every change.
	$effect(() => {
		if (!draft || !chosen) return;
		const b = buildStatusBody(chosen, $state.snapshot(input), current, zone);
		draft(b.ok ? b.body : null);
	});

	async function save() {
		const b = built();
		if (!b) return;
		if (!b.ok) {
			error = MISSING_TEXT[b.error];
			return;
		}
		error = '';
		const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${personId}/status`, b.body), {
			done: `Status set to ${chosen?.label ?? b.body.code}`,
			messages: PEOPLE_MESSAGES,
			onOk: () => {
				chosen = null;
				input = { ...EMPTY_INPUT };
				onsaved?.();
			}
		});
		if (r.status === 'error') error = r.message;
	}

	/**
	 * A meeting was booked (the wrap-up card's Book meeting): show MS chosen with its day and time,
	 * so the picker shows what the card will save (QA I2). Returns false when there is no meeting
	 * status to show.
	 */
	export function showBooked(at: string): boolean {
		const b = bookedMeeting(defs, input, at, zone);
		if (!b) return false;
		chosen = b.def;
		input = b.input;
		error = '';
		return true;
	}

	// "More…" acts only on a choice (a click, or Enter on an option), never on an arrow key.
	let moreValue = $state('');
	function pickMore(code: string) {
		const def = defs.find((d) => d.code === code);
		moreValue = '';
		if (def) pick(def);
	}
</script>

<OnboardFor
	bind:companyId={onboarding}
	ondone={() => {
		onboarded?.();
		if (!draft) onsaved?.();
	}}
/>

<div class="picker" data-testid="status-picker">
	{#if failed}
		<p class="hint">The statuses could not be loaded. Reload the page.</p>
	{:else}
		<div class="buttons" role="group" aria-label="Set status">
			{#each quick as d (d.code)}
				<button
					type="button"
					class="btn quiet chip"
					title={d.label}
					aria-label="{d.code}, {d.label}"
					aria-pressed={chosen?.code === d.code}
					data-testid="status-{d.code}"
					onclick={() => pick(d)}>{d.code}</button
				>
			{/each}
			{#if more.length}
				<div class="more">
					<Select
						bind:value={moreValue}
						label="More statuses"
						placeholder="More…"
						options={more.map((d) => ({ value: d.code, label: `${d.code} · ${d.label}` }))}
						onValueChange={pickMore}
						testid="status-more"
					/>
				</div>
			{/if}
		</div>

		{#if chosen && needsDetail}
			<div class="detail" data-testid="status-detail">
				<p class="what">{chosen.code} · {chosen.label}</p>
				{#if chosen.needs_follow_up}
					<div class="row">
						<span class="label">Follow up</span>
						{#each followUpChips(today) as c (c.label)}
							<button
								type="button"
								class="btn quiet chip"
								aria-pressed={input.followUpOn === c.date}
								data-testid="chip-{c.label}"
								onclick={() => (input.followUpOn = c.date)}>{c.label}</button
							>
						{/each}
						<DatePicker bind:value={input.followUpOn} label="Follow-up day" min={today} {today} placeholder="Pick date" />
						<label class="time"
							><span class="sr-only">Time (optional)</span><input class="input" type="time" bind:value={input.followUpTime} data-testid="follow-up-time" /></label
						>
					</div>
				{/if}
				{#if chosen.lane === 'meeting'}
					<div class="row">
						<span class="label">Meeting</span>
						<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} {today} placeholder="Pick day" />
						<label class="time"
							><span class="sr-only">Meeting time</span><input class="input" type="time" bind:value={input.meetingTime} data-testid="meeting-time" /></label
						>
						<input class="input remarks" placeholder="Remarks" aria-label="Meeting remarks" bind:value={input.meetingRemarks} />
						{#if !draft}
							<BookMeeting {personId} onbooked={() => onsaved?.()} />
						{/if}
					</div>
				{/if}
				{#if chosen.lane === 'closed' && reasonNeeded(current, chosen)}
					<div class="row">
						<label class="label" for="why-{personId}">Why not going ahead</label>
						<Select id="why-{personId}" bind:value={input.reason} placeholder="Choose a reason" options={reasons.map((r) => ({ value: r, label: r }))} testid="lost-reason" />
					</div>
				{/if}
				{#if error}<FormMessage message={error} />{/if}
				{#if !draft}
					<div class="actions">
						<button type="button" class="btn quiet" onclick={() => (chosen = null)}>Cancel</button>
						<button type="button" class="btn" aria-disabled={mutator.busy} onclick={save} data-testid="status-save">Save</button>
					</div>
				{/if}
			</div>
		{:else if error}
			<FormMessage message={error} />
		{/if}
	{/if}
</div>

<style>
	.picker {
		display: grid;
		gap: var(--space-3);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.chip[aria-pressed='true'] {
		border-color: var(--text-strong);
		background: var(--surface-3);
	}
	.more {
		min-width: 11rem;
	}
	.detail {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.what {
		margin: 0;
		font: var(--t-strong);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.label {
		min-width: 5.5rem;
		font: var(--t-label);
		color: var(--text-2);
	}
	.time input {
		width: 8rem;
	}
	.remarks {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	.hint {
		margin: 0;
		color: var(--text-2);
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
</style>
