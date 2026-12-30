<script lang="ts" module>
	import type { Booking } from './meeting-guards';

	/** What the look for a booked meeting found. */
	export type LeaveCheck = 'checking' | 'failed' | { booking: Booking | null };

	/** Save waits: not looked yet, the look failed, or a meeting found and nothing chosen. */
	export function leaveHeld(check: LeaveCheck | null, choice: string): boolean {
		return check === null || typeof check === 'string' || (!!check.booking && !choice);
	}
	/** Why it waits, beside Save. */
	export function leaveWhy(check: LeaveCheck | null): string {
		if (check === 'failed') return "Couldn't check for a booked meeting.";
		return check === null || check === 'checking' ? 'Checking for a booked meeting…' : 'Keep or cancel the meeting.';
	}
</script>

<script lang="ts">
	/** Leaving a meeting status with an invitation out: keep the meeting or cancel it. No default.
	 *  Only the caller's own meeting can be cancelled here. */
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import type { MeetingList } from '../google/types';
	import { bookedMeetingText, comingBooking, othersMeetingText } from './meeting-guards';

	let {
		personId,
		meetingId = null,
		zone,
		check = $bindable(null),
		choice = $bindable('')
	}: { personId: string; meetingId?: string | null; zone: string; check?: LeaveCheck | null; choice?: '' | 'keep' | 'cancel' } = $props();
	const name = $props.id();

	async function look() {
		check = 'checking';
		choice = '';
		try {
			const r = await api(fetch, `/api/sales/meetings?person_id=${personId}`);
			if (!r.ok) throw new Error();
			const list = (await r.json()) as MeetingList;
			check = { booking: comingBooking(list.meetings, new Date(), meetingId) };
		} catch {
			check = 'failed';
		}
	}
	onMount(() => void look());
	const booking = $derived(check && typeof check !== 'string' ? check.booking : null);
</script>

{#if check === 'failed'}
	<div class="failed" role="alert" data-testid="leave-meeting-failed">
		<p>Couldn't check for a booked meeting.</p>
		<button type="button" class="btn quiet" onclick={look} data-testid="leave-meeting-retry">Try again</button>
	</div>
{:else if booking}
	<fieldset data-testid="leave-meeting">
		<legend>{bookedMeetingText(booking.at, zone)}</legend>
		<!-- The server stops the lead's reminders once the status is not a meeting. -->
		<label><input type="radio" {name} value="keep" bind:group={choice} data-testid="leave-meeting-keep" /> Keep the meeting (reminders stop)</label>
		{#if booking.mine}
			<label><input type="radio" {name} value="cancel" bind:group={choice} data-testid="leave-meeting-cancel" /> Cancel the meeting and tell the client</label>
		{:else}
			<p data-testid="leave-meeting-others">{othersMeetingText(booking.holder)}</p>
		{/if}
	</fieldset>
{/if}

<style>
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	legend {
		padding: 0;
		margin-bottom: var(--space-2);
		color: var(--text-strong);
		font-weight: 600;
	}
	p {
		margin: 0;
	}
	.failed {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
</style>
