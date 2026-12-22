<script lang="ts">
	/**
	 * Book meeting (design §8.8): date, time, length and who joins from the team. The tool puts an
	 * event with a Google Meet link on the rep's own calendar, invites the person and the chosen
	 * colleagues, sets MS with the meeting time, and shows a ready text to copy into WhatsApp.
	 * Times are typed in the rep's own time; the person's local time is shown beside.
	 *
	 * The meeting's day and time are asked once (17 Dec): when the outcome form (or the lead's
	 * Meeting scheduled) already has them, they come in here as `day` and `time`, shown as one line
	 * with Change, not asked again. The outcome's meeting remarks go on the calendar event.
	 */
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { api, postJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { timeOptions } from '$lib/admin/hours';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { repZone } from '../rep-zone';
	import ConnectGoogle from './ConnectGoogle.svelte';
	import { WHY_NOT } from './composer';
	import { GOOGLE_REFUSALS, LENGTHS, clockIn, defaultStart, givenStart, inputsFor, instantOf, oddHour, onceOnly, resultOf, whenText } from './book-meeting';
	import type { GoogleStatus, Meeting, MeetingList, TeamMember } from './types';

	let { personId, onbooked, open = $bindable(false), button = true, label = 'Book meeting', day: givenDay = '', time: givenTime = '', remarks = '' }: {
		personId: string;
		onbooked?: (m: { at: string }) => void;
		/** Whether the window is open: the "…" menu of the lead page opens it. */
		open?: boolean;
		/** Draw the Book meeting button (false when a menu opens the window instead). */
		button?: boolean;
		/** The button's words. */
		label?: string;
		/** The meeting's day and time already chosen (`YYYY-MM-DD`, `HH:MM` on the rep's clock):
		 *  shown, not asked again, while they are still ahead. */
		day?: string;
		time?: string;
		/** The meeting's remarks, for the calendar event. */
		remarks?: string;
	} = $props();

	let date = $state('');
	let time = $state('');
	let minutes = $state<number>(30);
	let team = $state<string[]>([]);
	let invitePerson = $state(true);
	let personZone = $state<string | null>(null);
	let members = $state<TeamMember[]>([]);
	let google = $state<GoogleStatus | null>(null);
	let message = $state('');
	let result = $state<ReturnType<typeof resultOf> | null>(null);
	let noEmail = $state(false);
	/** The day and time came from the outcome: one line with Change, not the fields. */
	let fixed = $state(false);
	/** The time (ISO) whose odd hour the rep has been asked about: Book again goes ahead. */
	let asked = $state('');
	const mutator = createMutator();
	let finish = onceOnly<{ at: string }>((m) => onbooked?.(m));

	// Typed in the rep's own zone, the same as the status picker's meeting time (review P10).
	const zone = $derived(repZone.zone);
	const today = $derived(repZone.today());
	const at = $derived(instantOf(date, time, zone));
	const theirTime = $derived(at && personZone ? clockIn(at, personZone) : null);
	const sameTime = $derived(at && personZone ? clockIn(at, zone) === clockIn(at, personZone) : true);
	const odd = $derived(at ? oddHour(at, personZone, zone) : null);
	const confirming = $derived(!!odd && asked === at?.toISOString());

	async function prepare() {
		// The day and time already chosen show at once; the default waits for the person's zone.
		const given = givenStart(givenDay, givenTime, zone, new Date());
		fixed = given !== null;
		if (given) ({ date, time } = given);
		const [list, status] = await Promise.all([
			api(fetch, `/api/sales/meetings?person_id=${personId}`).then((r) => (r.ok ? (r.json() as Promise<MeetingList>) : null)),
			api(fetch, '/api/sales/google').then((r) => (r.ok ? (r.json() as Promise<GoogleStatus>) : null))
		]).catch(() => [null, null] as const);
		personZone = list?.person_time_zone ?? null;
		members = list?.team ?? [];
		google = status;
		if (!given) ({ date, time } = inputsFor(defaultStart(new Date(), personZone, minutes), zone));
	}

	$effect(() => {
		if (!open) return;
		untrack(() => {
			message = '';
			result = null;
			team = [];
			noEmail = false;
			asked = '';
			invitePerson = true;
			finish = onceOnly<{ at: string }>((m) => onbooked?.(m));
			prepare();
		});
	});

	async function book(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		if (!at) {
			message = 'Pick a date and a time.';
			return;
		}
		if (odd && asked !== at.toISOString()) {
			asked = at.toISOString();
			return;
		}
		const r = await mutator.run<Meeting>(
			() =>
				postJson(fetch, '/api/sales/meetings', {
					person_id: personId,
					at: at.toISOString(),
					minutes,
					team_user_ids: team,
					invite_person: invitePerson,
					...(remarks.trim() ? { remarks: remarks.trim() } : {})
				}),
			{
				messages: {
					...WHY_NOT,
					...GOOGLE_REFUSALS,
					no_email: 'This person has no email address, so they cannot be invited. Book it without inviting them, or add their address first.',
					in_the_past: 'That time has already passed.',
					unknown_team_member: 'One of the people chosen is not on the sales team.'
				},
				onSettled: (res) => {
					if (res.status === 'error' && res.code === 'no_email') noEmail = true;
					if (res.status === 'error' && (res.code === 'not_connected' || res.code === 'needs_reconnect'))
						google = { state: res.code, email: google?.email ?? null };
				}
			}
		);
		if (r.status === 'ok' && r.data) {
			result = resultOf(r.data);
			finish({ at: r.data.at });
		} else {
			message = messageOf(r);
		}
	}

	async function copy() {
		if (!result) return;
		try {
			await navigator.clipboard.writeText(result.copyText);
			toast('Copied');
		} catch {
			toast('Could not copy. Select the text and copy it yourself.', 'error');
		}
	}
</script>

{#if button}
	<button type="button" class="btn quiet" onclick={() => (open = true)} data-testid="book-meeting">{label}</button>
{/if}

<Dialog bind:open title={result ? 'Meeting booked' : 'Book a meeting'} dismissible={!mutator.busy}>
	{#if result}
		<div class="result" data-testid="meeting-result">
			{#if result.meetUrl}
				<p>Google Meet: <a href={result.meetUrl} target="_blank" rel="noopener noreferrer" data-testid="meet-link">{result.meetUrl}</a></p>
			{/if}
			<label class="copy-label" for="meeting-copy-text">Text to send</label>
			<textarea id="meeting-copy-text" class="input" rows="4" readonly value={result.copyText} data-testid="meeting-copy-text"></textarea>
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Close</button>
				<button type="button" class="btn" onclick={copy} data-testid="meeting-copy">Copy</button>
			</div>
		</div>
	{:else if google && google.state !== 'connected'}
		<ConnectGoogle status={google} returnTo={page.url.pathname} compact />
	{:else}
		<form class="ui-form" onsubmit={book} novalidate>
			{#if fixed}
				<p class="fixed" data-testid="meeting-when">
					<span>{whenText(date, time)}{theirTime && !sameTime ? ` (${theirTime} their time)` : ''}</span>
					<button type="button" class="btn text small" onclick={() => (fixed = false)} data-testid="meeting-change">Change</button>
				</p>
			{:else}
				<div class="when">
					<Field label="Date" width="date">
						{#snippet children(a)}<DatePicker bind:value={date} label="Meeting day" min={today} {today} testid="meeting-date" {...a.kit} />{/snippet}
					</Field>
					<Field label="Time" width="date" hint={theirTime && !sameTime ? `${theirTime} their time` : undefined}>
						{#snippet children(a)}<Select bind:value={time} options={timeOptions([time])} placeholder="Pick a time" testid="meeting-time" {...a.kit} />{/snippet}
					</Field>
				</div>
			{/if}
			<fieldset class="lengths">
				<legend>Length</legend>
				{#each LENGTHS as l (l)}
					<label><input type="radio" name="meeting-length" value={l} bind:group={minutes} /> {l} min</label>
				{/each}
			</fieldset>
			{#if members.length > 0}
				<fieldset class="team">
					<legend>Who joins from the team</legend>
					{#each members as m (m.id)}
						<label><input type="checkbox" value={m.id} bind:group={team} /> {m.name}</label>
					{/each}
				</fieldset>
			{/if}
			{#if noEmail}
				<label class="invite"><input type="checkbox" bind:checked={invitePerson} data-testid="meeting-invite-person" /> Invite the person by email</label>
			{/if}
			{#if confirming}
				<p class="odd" role="alert" data-testid="meeting-odd-hour">{odd}</p>
			{/if}
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
				<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="meeting-book">{confirming ? 'Book anyway' : 'Book'}</button>
			</div>
		</form>
	{/if}
</Dialog>

<style>
	.when {
		display: flex;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
	}
	legend {
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-1);
		width: 100%;
	}
	.odd {
		margin: 0;
		color: var(--text-strong);
		font-weight: 600;
	}
	.fixed {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-strong);
	}
	.result {
		display: grid;
		gap: var(--space-3);
	}
	.result p {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.copy-label {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
