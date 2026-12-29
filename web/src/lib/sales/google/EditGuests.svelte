<script lang="ts">
	/**
	 * Edit guests of a booked meeting (the owner, 27 Dec): the same guest editing as Book meeting.
	 * The colleagues ticked, the extra guests added or removed, and the client's address corrected
	 * (saved to the lead). The client always stays invited. Saving patches the meeting; Google sends
	 * the change to everyone invited.
	 */
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { EMAIL_INVALID } from '../email-rule';
	import { CALENDAR_NOT_CONNECTED, EMAIL_REFUSALS, GUEST_REFUSALS, addGuest, clientEmailBody, emailOk, guestsBefore, guestsOnMeeting, guestsSavedText, type Guest } from './book-meeting';
	import { WHY_NOT } from './composer';
	import MeetingGuests from './MeetingGuests.svelte';
	import type { MeetingList } from './types';

	let { meetingId, guests: current = [], mine = true, list, open = $bindable(false), onsaved }: {
		meetingId: string;
		/** The meeting's guests as they are. */
		guests?: Guest[];
		/** The meeting is on the caller's own calendar. */
		mine?: boolean;
		/** The lead's meetings list: the client, the team and the organizer. */
		list: MeetingList | null;
		open?: boolean;
		onsaved?: () => void;
	} = $props();

	let team = $state<string[]>([]);
	let extras = $state<string[]>([]);
	let draft = $state('');
	let addError = $state<string | null>(null);
	let changing = $state(false);
	let correction = $state('');
	let touched = $state(false);
	let message = $state('');
	const mutator = createMutator();

	// This meeting's organizer, who may not be who would organize a new booking.
	const organizer = $derived(current.find((g) => g.role === 'organizer') ?? list?.organizer ?? null);
	const members = $derived.by(() => {
		const theirs = organizer?.email?.toLowerCase();
		const all = [...(list?.team ?? []), ...(list?.organizer ? [list.organizer] : [])];
		return all.filter((m) => m.email?.toLowerCase() !== theirs);
	});
	/** The client's address now: the lead's, else the one already on the invitation. */
	const onFile = $derived(list?.person_email ?? current.find((g) => g.role === 'client')?.email ?? null);
	const correctionValid = $derived(emailOk(correction));
	const correctionError = $derived(changing && touched && !correctionValid ? EMAIL_INVALID : null);
	const shownClient = $derived(changing && correctionValid ? correction.trim().toLowerCase() : onFile);
	const guests = $derived(guestsBefore({ name: list?.person_name || 'The client', email: shownClient }, members, team, extras, organizer, mine));

	$effect(() => {
		if (!open) return;
		untrack(() => {
			({ team, extras } = guestsOnMeeting(current, members));
			draft = '';
			addError = null;
			// No address for the client yet: the box is open at once.
			changing = !onFile;
			correction = '';
			touched = false;
			message = '';
		});
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		if (changing && !correctionValid) {
			touched = true;
			message = EMAIL_INVALID;
			return;
		}
		let toSend = extras;
		if (draft.trim()) {
			const added = addGuest(extras, draft, { organizer: organizer?.email, invited: guests.filter((g) => g.role !== 'guest').map((g) => g.email) });
			addError = added.error;
			if (added.error) {
				message = `Add a guest: ${added.error}`;
				return;
			}
			toSend = extras = added.extras;
			draft = '';
		}
		const body = { team_user_ids: team, guests: toSend, ...clientEmailBody(list?.person_email ?? null, correction, changing) };
		const r = await mutator.run<{ invitation_sent?: boolean | null }>(() => sendJson(fetch, 'PATCH', `/api/sales/meetings/${meetingId}`, body), {
			done: (m) => guestsSavedText(m),
			invalidate: false,
			messages: {
				...WHY_NOT,
				...EMAIL_REFUSALS,
				...GUEST_REFUSALS,
				calendar_not_connected: CALENDAR_NOT_CONNECTED,
				not_your_calendar: 'Only the rep whose calendar it is on can change it.',
				in_the_past: 'This meeting has already passed.',
				unknown_team_member: 'One of the people chosen is not on the sales team.'
			},
			onOk: () => {
				open = false;
				onsaved?.();
			}
		});
		message = messageOf(r);
	}
</script>

<Dialog bind:open title="Edit guests" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={save} novalidate data-testid="edit-guests">
		{#if members.length > 0}
			<fieldset class="team">
				<legend>Who joins from the team</legend>
				{#each members as m (m.id)}
					<label><input type="checkbox" value={m.id} bind:group={team} /> <span class="name">{m.name}</span>{#if m.email}<span class="mail">{m.email}</span>{/if}</label>
				{/each}
			</fieldset>
		{/if}
		<MeetingGuests {guests} canChange={!!onFile} {correctionError} organizer={organizer?.email} {mine} bind:correction bind:changing bind:extras bind:draft bind:addError testid="edit-guests-list" />
		<p class="note">Google sends the change to everyone invited.</p>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="edit-guests-save">Save guests</button>
		</div>
	</form>
</Dialog>

<style>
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
	.note {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
