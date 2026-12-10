<script lang="ts">
	/**
	 * The person's meetings on the person page: when (the rep's time, and the person's beside it),
	 * the Meet link, and Move or Cancel for the rep whose calendar holds it. The tool keeps its own
	 * time: a change made in Google Calendar itself is not read back, and the line says so.
	 * A meeting set with the status only (MS in the status picker) shows its time, with nothing to
	 * move or cancel. `version` reloads the line (a meeting was just booked).
	 */
	import { onMount } from 'svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { repZone } from '../rep-zone';
	import { clockIn, inputsFor, instantOf, shownMeetings } from './book-meeting';
	import { WHY_NOT } from './composer';
	import type { MeetingList } from './types';

	let { personId, fromStatus = null, version = 0 }: {
		personId: string;
		/** The meeting time and remarks set with the status (the person's `meeting_at`). */
		fromStatus?: { at: string; remarks?: string | null } | null;
		version?: number;
	} = $props();

	let list = $state<MeetingList | null>(null);
	let moving = $state<string | null>(null);
	let date = $state('');
	let time = $state('');
	let message = $state('');
	const mutator = createMutator();

	async function load() {
		try {
			const res = await api(fetch, `/api/sales/meetings?person_id=${personId}`);
			if (res.ok) list = (await res.json()) as MeetingList;
		} catch {
			// The line is extra; the person page still works without it.
		}
	}

	$effect(() => {
		void version;
		void personId;
		load();
	});
	onMount(() =>
		onLive(['sales_person'], (changes, reset) => {
			if (reset || changes.some((c) => c.s === personId)) load();
		})
	);

	const booked = $derived(shownMeetings(list, fromStatus));
	// Shown and moved in the rep's own zone (design §8.8; review P10).
	const zone = $derived(repZone.zone);
	const day = (at: Date) => at.toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: zone });
	const messages = { ...WHY_NOT, not_your_calendar: 'Only the rep whose calendar it is on can change it.', in_the_past: 'That time has already passed.' };

	function startMove(id: string, at: string) {
		moving = id;
		({ date, time } = inputsFor(new Date(at), zone));
	}

	async function move(event: SubmitEvent, id: string) {
		event.preventDefault();
		const at = instantOf(date, time, zone);
		if (!at) return;
		const r = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/sales/meetings/${id}`, { at: at.toISOString() }), {
			done: 'Meeting moved. Google sent the new time to everyone invited',
			invalidate: false,
			messages,
			onOk: () => {
				moving = null;
				load();
			}
		});
		message = messageOf(r);
	}

	async function cancel(id: string) {
		if (!(await confirmAction({ title: 'Cancel this meeting?', body: 'Google tells everyone invited. The status stays as it is.', confirmLabel: 'Cancel meeting', cancelLabel: 'Keep it', danger: true })))
			return;
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/meetings/${id}`), {
			done: 'Meeting cancelled',
			invalidate: false,
			messages,
			onOk: load
		});
		message = messageOf(r);
	}
</script>

{#if booked.length > 0}
	<section class="meetings" aria-label="Meetings" data-testid="meeting-line">
		{#each booked as m (m.id ?? m.at)}
			{@const at = new Date(m.at)}
			<div class="meeting">
				<p>
					Meeting {day(at)}, {clockIn(at, zone)}{#if list?.person_time_zone && clockIn(at, list.person_time_zone) !== clockIn(at, zone)}
						({clockIn(at, list.person_time_zone)} their time){/if}{#if m.minutes} · {m.minutes} min{/if}{#if m.remarks} · {m.remarks}{/if}
					{#if m.meetUrl}· <a href={m.meetUrl} target="_blank" rel="noopener noreferrer">Meet link</a>{/if}
				</p>
				{#if m.id && m.mine}
					{@const id = m.id}
					{#if moving === id}
						<form class="move" onsubmit={(e) => move(e, id)}>
							<span class="lbl" aria-hidden="true">Date</span>
							<DatePicker bind:value={date} label="New meeting day" min={repZone.today()} today={repZone.today()} testid="meeting-move-date" />
							<span class="lbl" aria-hidden="true">Time</span>
							<Select bind:value={time} options={timeOptions([time])} label="New meeting time" placeholder="Pick a time" testid="meeting-move-time" />
							<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Move</button>
							<button type="button" class="btn quiet" onclick={() => (moving = null)}>Keep the time</button>
						</form>
					{:else}
						<button type="button" class="btn quiet" onclick={() => startMove(id, m.at)} data-testid="meeting-move">Move</button>
						<button type="button" class="btn quiet" onclick={() => cancel(id)} data-testid="meeting-cancel">Cancel meeting</button>
					{/if}
				{/if}
			</div>
		{/each}
		{#if booked.some((m) => m.id)}<p class="note">Check your calendar if this was changed there.</p>{/if}
		<FormMessage {message} />
	</section>
{/if}

<style>
	.meetings {
		display: grid;
		gap: var(--space-2);
	}
	.meeting {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.meeting p,
	.note {
		margin: 0;
	}
	.note {
		color: var(--text-2);
		font-size: 0.875rem;
	}
	.move {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.lbl {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
