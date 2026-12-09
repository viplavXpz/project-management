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
	import { istToday } from '$lib/format';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import BookMeeting from '../google/BookMeeting.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import { loadStatuses } from './statuses';
	import {
		EMPTY_INPUT,
		MISSING_TEXT,
		buildStatusBody,
		followUpChips,
		moreStatuses,
		quickStatuses,
		reasonNeeded,
		type StatusInput
	} from './status-picker';
	import type { SetStatusBody, StatusDef, StatusesResponse } from './types';

	let { personId, current, onsaved, draft, zone = 'Asia/Kolkata' }: {
		personId: string;
		/** The person's status code now. */
		current: string;
		onsaved?: () => void;
		draft?: (body: SetStatusBody | null) => void;
		zone?: string;
	} = $props();

	const mutator = useMutator();
	let loaded = $state<StatusesResponse | null>(null);
	let failed = $state(false);
	let chosen = $state<StatusDef | null>(null);
	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	let error = $state('');
	const today = istToday();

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

	function pick(def: StatusDef) {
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

	function pickMore(e: Event) {
		const code = (e.currentTarget as HTMLSelectElement).value;
		const def = defs.find((d) => d.code === code);
		(e.currentTarget as HTMLSelectElement).value = '';
		if (def) pick(def);
	}
</script>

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
				<label class="more">
					<span class="sr-only">More statuses</span>
					<select class="input" onchange={pickMore} data-testid="status-more">
						<option value="">More…</option>
						{#each more as d (d.code)}<option value={d.code}>{d.code} · {d.label}</option>{/each}
					</select>
				</label>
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
						<DatePicker bind:value={input.followUpOn} label="Follow-up day" min={today} placeholder="Pick date" />
						<label class="time"
							><span class="sr-only">Time (optional)</span><input class="input" type="time" bind:value={input.followUpTime} data-testid="follow-up-time" /></label
						>
					</div>
				{/if}
				{#if chosen.lane === 'meeting'}
					<div class="row">
						<span class="label">Meeting</span>
						<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} placeholder="Pick day" />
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
						<select id="why-{personId}" class="input" bind:value={input.reason} data-testid="lost-reason">
							<option value="">Choose a reason</option>
							{#each reasons as r (r)}<option value={r}>{r}</option>{/each}
						</select>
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
	.more select {
		min-width: 9rem;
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
