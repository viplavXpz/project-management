<script lang="ts">
	/**
	 * Book meeting (design §8.8): date, time, length and who joins from the team. The tool puts an
	 * event with a Google Meet link on the rep's own calendar, invites the person and the chosen
	 * colleagues, sets MS with the meeting time, and shows a ready text to copy into WhatsApp.
	 * Times are typed in the rep's own time; the person's local time is shown beside.
	 *
	 * The meeting's day and time are asked once (17 Dec): when the outcome form (or the lead's
	 * Meeting scheduled) already has them, they come in here as `day` and `time`, shown as one line
	 * with Change, not asked again. Only the note in the window's own box goes on the client's
	 * invitation (round 4, 5.1): the outcome form's remarks (labelled as going to the client) fill
	 * it; the lead's stored meeting remarks never do.
	 *
	 * The client is always invited (23 Dec): with no email on file (or a bounced one) the window
	 * asks for it first and saves it to the lead with the booking. The guests are listed before
	 * Book and on the result. A time outside 08:00 to 20:00 on the rep's clock is asked about.
	 * The outcome form's typed email comes in as `email` (asked once, review 23 Dec), and the address
	 * the invitation went to goes back with `onbooked`. A lead who opted out of email is said so up
	 * front, with Book greyed: no invitation can go.
	 *
	 * The guests (the owner, 27 Dec) are listed with their addresses: the client, you as organizer,
	 * the colleagues ticked and any extra guests. The rep may correct the client's address there
	 * (saved to the lead, `update_email`), add anyone by address and remove them again.
	 */
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { api, postJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { meetingTimeOptions, typedMeetingTime } from '$lib/admin/hours';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { repZone } from '../rep-zone';
	import ConnectGoogle from './ConnectGoogle.svelte';
	import { WHY_NOT } from './composer';
	import { EMAIL_NEEDED, EMAIL_REFUSALS, GOOGLE_REFUSALS, GUEST_REFUSALS, INVITATION_NOTE, LENGTHS, OPTED_OUT, addGuest, clientEmailBody, clockIn, defaultStart, emailOk, givenStart, guestsBefore, inputsFor, instantOf, invitedClient, oddHour, onceOnly, resultOf, whenText } from './book-meeting';
	import MeetingGuests from './MeetingGuests.svelte';
	import type { GoogleStatus, Meeting, MeetingList, TeamMember } from './types';
	import { EMAIL_INVALID } from '../email-rule';

	let { personId, onbooked, open = $bindable(false), button = true, label = 'Book meeting', day: givenDay = '', time: givenTime = '', remarks = '', email: givenEmail = '' }: {
		personId: string;
		/** Booked: its instant, and the client's address the invitation went to. */
		onbooked?: (m: { at: string; email?: string | null }) => void;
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
		/** Remarks for the client's invitation already typed (the outcome form's box, which says it
		 *  goes to the client): fills the window's own box. Never the lead's stored remarks. */
		remarks?: string;
		/** The client's email already typed (the outcome form's box): fills the window's own. */
		email?: string;
	} = $props();

	let date = $state('');
	let time = $state('');
	let minutes = $state<number>(30);
	let team = $state<string[]>([]);
	let personZone = $state<string | null>(null);
	/** The lead's name and the address the invitation goes to; `loaded` once they are known. */
	let clientName = $state('');
	let clientEmail = $state<string | null>(null);
	/** The lead opted out of email: no invitation can go, so no booking. */
	let optedOut = $state(false);
	let loaded = $state(false);
	/** The lead's email is known (the meetings list answered); else the server decides. */
	let listed = $state(false);
	/** The client's email typed here, when the lead has none. */
	let typedEmail = $state('');
	let emailTouched = $state(false);
	/** The note for the client's invitation, shown and changeable before Book. */
	let note = $state('');
	let members = $state<TeamMember[]>([]);
	/** The caller as organizer (their Google account's address). */
	let organizer = $state<TeamMember | null>(null);
	/** It goes on the lead's rep's calendar: they organize it, and the caller needs no Google. */
	let forRep = $state(false);
	/** Extra guests added by address, the one still typed in the box, and why it was refused. */
	let extras = $state<string[]>([]);
	let draft = $state('');
	let addError = $state<string | null>(null);
	/** The client's address on file, corrected here (saved to the lead with the booking). */
	let changing = $state(false);
	let correction = $state('');
	let correctionTouched = $state(false);
	let google = $state<GoogleStatus | null>(null);
	let message = $state('');
	let result = $state<ReturnType<typeof resultOf> | null>(null);
	/** The day and time came from the outcome: one line with Change, not the fields. */
	let fixed = $state(false);
	/** The time (ISO) whose odd hour the rep has been asked about: Book again goes ahead. */
	let asked = $state('');
	const mutator = createMutator();
	type Booked = { at: string; email?: string | null };
	let finish = onceOnly<Booked>((m) => onbooked?.(m));

	// Typed in the rep's own zone, the same as the status picker's meeting time (review P10).
	const zone = $derived(repZone.zone);
	const today = $derived(repZone.today());
	const at = $derived(instantOf(date, time, zone));
	const theirTime = $derived(at && personZone ? clockIn(at, personZone) : null);
	const sameTime = $derived(at && personZone ? clockIn(at, zone) === clockIn(at, personZone) : true);
	const odd = $derived(at ? oddHour(at, personZone, zone) : null);
	const confirming = $derived(!!odd && asked === at?.toISOString());
	const needsEmail = $derived(loaded && listed && !clientEmail && !optedOut);
	const emailValid = $derived(emailOk(typedEmail));
	const emailError = $derived(needsEmail && emailTouched && typedEmail.trim() && !emailValid ? EMAIL_INVALID : null);
	const correctionValid = $derived(emailOk(correction));
	const correctionError = $derived(changing && correctionTouched && !correctionValid ? EMAIL_INVALID : null);
	const shownClient = $derived(needsEmail ? (emailValid ? typedEmail.trim().toLowerCase() : null) : changing && correctionValid ? correction.trim().toLowerCase() : clientEmail);
	const guests = $derived(guestsBefore({ name: clientName || 'The client', email: shownClient, optedOut }, members, team, extras, organizer, !forRep));
	const bookBlocked = $derived(!loaded || optedOut || (needsEmail && !emailValid));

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
		clientName = list?.person_name ?? '';
		clientEmail = list?.person_email ?? null;
		optedOut = !!list?.person_opted_out;
		listed = list !== null;
		loaded = true;
		members = list?.team ?? [];
		organizer = list?.organizer ?? null;
		forRep = !!list?.for_rep;
		google = status;
		if (!given) ({ date, time } = inputsFor(defaultStart(new Date(), personZone, minutes), zone));
	}

	/** The lead's email as it is on file now (it changed while the window was open). */
	async function refreshClient() {
		const list = await api(fetch, `/api/sales/meetings?person_id=${personId}`)
			.then((r) => (r.ok ? (r.json() as Promise<MeetingList>) : null))
			.catch(() => null);
		if (!list) return;
		clientName = list.person_name ?? clientName;
		clientEmail = list.person_email ?? null;
		optedOut = !!list.person_opted_out;
		listed = true;
	}

	$effect(() => {
		if (!open) return;
		untrack(() => {
			message = '';
			result = null;
			team = [];
			asked = '';
			loaded = false;
			listed = false;
			typedEmail = givenEmail.trim();
			emailTouched = false;
			note = remarks.trim();
			optedOut = false;
			extras = [];
			draft = '';
			addError = null;
			changing = false;
			correction = '';
			correctionTouched = false;
			finish = onceOnly<Booked>((m) => onbooked?.(m));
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
		if (!loaded) return;
		if (optedOut) {
			message = OPTED_OUT;
			return;
		}
		if (needsEmail && !emailValid) {
			emailTouched = true;
			message = EMAIL_NEEDED;
			return;
		}
		if (changing && !correctionValid) {
			correctionTouched = true;
			message = EMAIL_INVALID;
			return;
		}
		// A guest still typed in the box goes too, once it is an address.
		if (draft.trim()) {
			const added = addGuest(extras, draft, { organizer: organizer?.email, invited: guests.filter((g) => g.role !== 'guest').map((g) => g.email) });
			addError = added.error;
			if (added.error) {
				message = `Add a guest: ${added.error}`;
				return;
			}
			extras = added.extras;
			draft = '';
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
					...(extras.length ? { guests: extras } : {}),
					...(needsEmail ? { email: typedEmail.trim() } : clientEmailBody(clientEmail, correction, changing)),
					...(note.trim() ? { remarks: note.trim() } : {})
				}),
			{
				messages: {
					...WHY_NOT,
					...GOOGLE_REFUSALS,
					...EMAIL_REFUSALS,
					...GUEST_REFUSALS,
					in_the_past: 'That time has already passed.',
					unknown_team_member: 'One of the people chosen is not on the sales team.'
				},
				onSettled: (res) => {
					// The lead's email changed under the window: show what is on file now.
					if (res.status === 'error' && (res.code === 'no_email' || res.code === 'has_email' || res.code === 'opted_out')) refreshClient();
					if (res.status === 'error' && (res.code === 'not_connected' || res.code === 'needs_reconnect'))
						google = { state: res.code, email: google?.email ?? null };
				}
			}
		);
		if (r.status === 'ok' && r.data) {
			result = resultOf(r.data);
			finish({ at: r.data.at, email: invitedClient(r.data) });
		} else {
			message = messageOf(r);
		}
	}

	/** The odd-hour question, brought into view as it shows: on a phone it stood under the
	 *  window's pinned buttons (UI review, 23 Dec). */
	function seen(node: HTMLElement) {
		node.scrollIntoView?.({ block: 'nearest' });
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
			{#if result.note}
				<p role="status" data-testid="meeting-owner-not-connected">{result.note}</p>
			{/if}
			{#if result.guests.length > 0}
				<MeetingGuests guests={result.guests} mine={result.mine} editable={false} testid="meeting-result-guests" />
			{/if}
			<label class="copy-label" for="meeting-copy-text">Text to send</label>
			<textarea id="meeting-copy-text" class="input" rows="4" readonly value={result.copyText} data-testid="meeting-copy-text"></textarea>
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Close</button>
				<button type="button" class="btn" onclick={copy} data-testid="meeting-copy">Copy</button>
			</div>
		</div>
	{:else if google && google.state !== 'connected' && !forRep}
		<ConnectGoogle status={google} returnTo={page.url.pathname} compact oncancel={() => (open = false)} />
	{:else}
		<form class="ui-form" onsubmit={book} novalidate>
			{#if optedOut}
				<p class="ask" id="meeting-opted-out" data-testid="meeting-opted-out">{OPTED_OUT}</p>
			{:else if needsEmail}
				<div class="ask-email" data-testid="meeting-email-ask">
					<p class="ask">{EMAIL_NEEDED}</p>
					<Field label="Client's email" error={emailError}>
						{#snippet children(a)}<input class="input" type="email" bind:value={typedEmail} onblur={() => (emailTouched = true)} autocomplete="off" placeholder="name@company.com" {...a.input} data-testid="meeting-email" />{/snippet}
					</Field>
				</div>
			{/if}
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
						{#snippet children(a)}<Select bind:value={time} options={meetingTimeOptions([time])} typed={typedMeetingTime} placeholder="Pick a time" testid="meeting-time" {...a.kit} />{/snippet}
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
						<label><input type="checkbox" value={m.id} bind:group={team} /> <span class="name">{m.name}</span>{#if m.email}<span class="mail">{m.email}</span>{/if}</label>
					{/each}
				</fieldset>
			{/if}
			<Field label={INVITATION_NOTE} optional>
				{#snippet children(a)}<textarea class="input" rows="2" maxlength="1000" bind:value={note} {...a.input} data-testid="meeting-note"></textarea>{/snippet}
			</Field>
			{#if listed}
				<MeetingGuests {guests} editable={!optedOut} canChange={!!clientEmail && !needsEmail} {correctionError} organizer={organizer?.email} mine={!forRep} bind:correction bind:changing bind:extras bind:draft bind:addError />
			{/if}
			{#if confirming}
				<p class="odd" role="alert" use:seen data-testid="meeting-odd-hour">{odd}</p>
			{/if}
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
				<button type="submit" class="btn" aria-disabled={mutator.busy || bookBlocked ? 'true' : undefined} aria-describedby={optedOut ? 'meeting-opted-out' : undefined} data-testid="meeting-book">{confirming ? 'Book anyway' : 'Book'}</button>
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
	.ask-email {
		display: grid;
		gap: var(--space-2);
	}
	.ask {
		margin: 0;
		color: var(--text-strong);
	}
	.team label {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 0 var(--space-1);
		overflow-wrap: anywhere;
	}
	.team .mail {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
