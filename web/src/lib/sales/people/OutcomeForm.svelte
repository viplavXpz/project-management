<script lang="ts">
	/**
	 * The outcome form of the lead page (sales redesign, Part 3), in place of the floating wrap-up
	 * card. "What happened?": the quick statuses by name, "More" for the rest. After a call it opens
	 * by itself with focus in it; a rep can also open it by hand ("Log an outcome", no call).
	 *
	 * - Not connected: one press, "No answer" (NR, counts the try, sets the retry), with Call
	 *   again, WhatsApp and Call back on… (the server keeps a lead nobody has reached at No
	 *   response with that day: the try counts and it still parks, B9; a qualified lead keeps its
	 *   status and gets only the day, round 4, 1.2). Closing Call back on… drops the day picked in
	 *   it, so Save does what the line says (round 4, 3.1).
	 * - Connected (or by hand): a status, the follow-up (Later today, Tomorrow, 3 days, Next week,
	 *   Pick; a time), the meeting, the reason, a remark, Email the brochure, Book meeting.
	 * - The meeting's day and time are asked once (17 Dec): with a meeting status chosen, Book meeting
	 *   sits beside its day and time and takes them; booked, they show as booked (move the meeting
	 *   from the lead page's meeting line). Booked first, the status and its time follow the booking.
	 * - Keys while it has focus: 1 to 6 pick a quick status, T tomorrow, L later today, Enter
	 *   (a status chosen, focus not in the remark or on another button) or Ctrl+Enter (anywhere)
	 *   save and next. Escape is ignored while the outcome is unsaved.
	 * - It fits a 1366 x 768 window (screen review 07, ruling 3): the statuses are a 3 x 2 grid, the
	 *   date step opens inside the panel, the middle scrolls if it must and Save and next stays
	 *   pinned at the foot.
	 * - Leaving Meeting scheduled with a booked meeting ahead asks Keep or Cancel (no default). A
	 *   meeting time saved without booking is asked about at an odd hour, and "Save without booking"
	 *   asks once that no invite goes.
	 * - If the status was removed meanwhile the server refuses; the sentence shows and what was
	 *   typed stays (review focus 2).
	 * - Mail brochure and Meeting scheduled need the client's email (23 Dec): on a lead with none (or
	 *   a bounced one) the form asks for it and Save waits for a valid one; it is saved with the
	 *   outcome, in the same request. Book meeting starts from the address typed here, and once
	 *   booked the address it invited counts as the lead's: the box goes, Save is ready, and the
	 *   save sends no email of its own over the one the invitation went to.
	 */
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { onMount, tick, untrack } from 'svelte';
	import { meetingTimeOptions, timeOptions, typedMeetingTime } from '$lib/admin/hours';
	import { api, sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE } from '$lib/ui/icons';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { askToClose, useUnsaved } from '$lib/ui/unsaved.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { askCallingHours } from '../calls/calling-hours.svelte';
	import { callItem } from '../calls/menu';
	import BookMeeting from '../google/BookMeeting.svelte';
	import { whenText } from '../google/book-meeting';
	import { emailBrochure } from '../google/brochure';
	import EmailNeeded from '../EmailNeeded.svelte';
	import { emailLabel, emailStep } from '../email-rule';
	import OnboardFor from '../lead/OnboardFor.svelte';
	import { ONBOARD_TEXT, statusChoice } from '../lead/onboard';
	import { laterTodayText } from '../followups';
	import { backOnListText } from '../day/today';
	import { groupNumber } from './brief';
	import { repZone } from '../rep-zone';
	import { whatsappItem } from '../whatsapp/menu';
	import { wrapUp, type PendingWrapUp } from '../wrapup.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import {
		afterRefusal,
		closeAction,
		enterSaves as enterSavesAt,
		escapeAction,
		followChips,
		outcomeKey,
		refusalText,
		saveLabel,
		saveReady,
		saveWhy,
		savePlan,
		statusKeys,
		statusNote,
		bookedPick,
		keepNoteDraft,
		readNoteDraft,
		extrasBook,
		meetingBookedPick
	} from './outcome';
	import { loadStatuses } from './statuses';
	import KeepNextAction from './KeepNextAction.svelte';
	import LeaveMeeting, { leaveHeld, leaveWhy, type LeaveCheck } from './LeaveMeeting.svelte';
	import OddHourAsk from './OddHourAsk.svelte';
	import { cancelMeeting } from './meeting-cancel';
	import { needsCancelChoice, oddMeetingAsk, type OddMeeting } from './meeting-guards';
	import { nextActionLine, withKeep, type BeforeNext } from './next-action-line';
	import NextActionFields from './NextActionFields.svelte';
	import { ACTION_LABEL, waitingWords } from './next-action';
	import {
		EMPTY_INPUT,
		MISSING_TEXT,
		bookedLine,
		bookedMeeting,
		buildStatusBody,
		meetingPrefill,
		moreStatuses,
		quickStatuses,
		saveCheck,
		wallClock,
		type StatusInput
	} from './status-picker';
	import type { LastCall, PersonDetail, SetStatusBody, StatusDef, WrapUpResult } from './types';
	import { closedNoMobileText, comesBackText, formFor, noAnswerHeading } from './wrapup-form';

	/** The statuses whose misses count tries (the server's `COUNTS_TRIES`, domain/sales/status.rs). */
	const COUNTS_TRIES: readonly string[] = ['UNKNOWN', 'FU', 'NR', 'NC'];
	/** Closed statuses of a lead nobody reached (round 6, area 1's 1.1). */
	const NEVER_REACHED: readonly string[] = ['NC', 'NNF'];
	/** The day and the half of it (before or after 13:00, the retry rule's line) `at` falls in on
	 *  `zone`'s clock; null for a zone the browser does not know. */
	function halfDay(at: Date, zone: string): string | null {
		try {
			const p = new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', hourCycle: 'h23' }).formatToParts(at);
			const v = (t: string) => p.find((x) => x.type === t)?.value ?? '';
			return `${v('year')}-${v('month')}-${v('day')} ${Number(v('hour')) < 13 ? 'am' : 'pm'}`;
		} catch {
			return null;
		}
	}
	/** The lead's last logged call was a miss in this same morning or afternoon of the lead's clock
	 *  (`zone`, the server's, by Today's rule): D11, a second miss there is not counted again. */
	function missedThisHalfDay(last: LastCall | null | undefined, zone: string): boolean {
		if (!last || last.connected !== false) return false;
		const then = halfDay(new Date(last.at), zone);
		return then !== null && then === halfDay(new Date(), zone);
	}

	let { person, pending = null, onclose, next: queueNext, onsave, onwhatsapp, onemailbrochure, editing = null, bare = false, dirty: isDirty = $bindable(false) }: {
		/** "Change" on your latest outcome (CRM feedback, 14 Dec): the form changes that entry in
		 *  place instead of saving a new outcome. It opens with what the entry says (review 8.6). */
		editing?: {
			entryId: string;
			kind: 'call' | 'status';
			connected: boolean;
			status?: string | null;
			remark?: string | null;
			followUpOn?: string | null;
			followUpTime?: string | null;
			reason?: string | null;
			/** When the outcome was saved, and the lead just before it (none: no next action line). */
			at?: string;
			before?: BeforeNext | null;
		} | null;
		/** "WhatsApp instead": the page opens its WhatsApp tab in place (no reload), in view, with
		 *  the box ready. Without it, the WhatsApp entry's own address. */
		onwhatsapp?: () => void;
		/** "Email the brochure": the page opens its Email box with the "Brochure" template (17 Dec:
		 *  the brochure is an email template with its PDF). Not offered without it. */
		onemailbrochure?: () => void;
		/** Inside a sheet that has its own title (a phone): the heading is kept for screen readers
		 *  and the focus, not drawn a second time. */
		bare?: boolean;
		/** Something is typed or chosen (the phone sheet then ignores Escape). */
		dirty?: boolean;
		/** The calling layout: where Save and next goes, asked once the outcome is saved (the
		 *  queue's next lead, or null after the last one: the page stays). Without it, the
		 *  server's next (a call's wrap-up) or Today's first other lead (by hand). */
		next?: (personId: string) => Promise<string | null>;
		/** A save of this person's outcome begins (the calling layout notes where the lead was). */
		onsave?: (personId: string) => void;
		person: PersonDetail;
		/** The call waiting for its outcome, when there is one for this person. */
		pending?: PendingWrapUp | null;
		/** Close a form opened by hand (not offered while a call waits). */
		onclose?: () => void;
	} = $props();

	const mutator = useMutator();
	const brochure = $derived(emailBrochure(person, (page.data.me?.sales_caps ?? []).includes('sales.settings')));
	const kind = $derived(editing ? (editing.kind === 'call' ? 'either' : 'connected') : formFor(pending?.connected));
	/** "Call from my phone" (review 8.1, and on a phone's sheet too since B10, owner 25 Dec):
	 *  nothing is picked until the rep says how the call went, so a Save pressed at once can never
	 *  log a miss for a call that was answered (a wrong miss counts a try and can park the lead). */
	const firstPick = (): 'no_answer' | 'connected' | null =>
		editing ? (editing.connected ? 'connected' : 'no_answer') : pending?.source === 'phone' ? null : 'no_answer';
	let picked = $state<'no_answer' | 'connected' | null>(untrack(firstPick));
	$effect(() => {
		if (editing) picked = editing.connected ? 'connected' : 'no_answer';
	});
	const form = $derived<'no_answer' | 'connected'>(!pending && !editing ? 'connected' : kind === 'either' ? (picked ?? 'no_answer') : kind);
	/** Waiting for the rep to say Answered or No answer. */
	const undecided = $derived(!editing && pending !== null && kind === 'either' && picked === null);
	/** The number "Call from my phone" dialled, shown large on a laptop with Copy. */
	const dialled = $derived(pending?.source === 'phone' && !bare ? ((person.phones.find((p) => p.is_main) ?? person.phones[0])?.e164 ?? '') : '');
	async function copyNumber() {
		try {
			await navigator.clipboard.writeText(dialled);
			toast('Number copied');
		} catch {
			toast('The number could not be copied. Select it instead.', 'warning');
		}
	}

	let defs = $state<StatusDef[]>([]);
	let waitingOptions = $state<string[]>([]);
	let chosen = $state<StatusDef | null>(null);
	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	/** The meeting booked from this form (its instant): its day and time are then fixed here. */
	let bookedAt = $state<string | null>(null);
	/** The client's address that booking invited (saved to the lead with it): the form asks no
	 *  more, and sends no email of its own over it. */
	let bookedEmail = $state<string | null>(null);
	let later = $state(false);
	let remark = $state('');
	/** The note came back from the tab's storage and was never saved: the field says so. */
	let restored = $state(false);
	let callBackOpen = $state(false);
	/** Do and Waiting for stay folded until "change" (29 Dec): the defaults fit most calls. */
	let actionOpen = $state(false);
	/** On a small laptop the note is one line until it is first used; it never folds back under the
	 *  pointer. */
	let noteOpened = $state(false);
	let callBackDay = $state('');
	let error = $state('');
	/** The client's email typed into the form's email box (Mail brochure, Meeting scheduled). */
	let emailTyped = $state('');
	/** The server said the lead has no email (its copy is newer than this page's). */
	let emailRefused = $state(false);
	/** Save was pressed while the email box still waited: the box is marked. */
	let emailPressed = $state(false);
	let saving = $state(false);
	let moreValue = $state('');
	let onboarding = $state<string | null>(null);
	let heading: HTMLElement | undefined = $state();
	let root: HTMLElement | undefined = $state();

	const zone = $derived(repZone.zone);
	const today = $derived(repZone.today());
	const chips = $derived(followChips(today));

	onMount(() => {
		void loadStatuses(fetch)
			.then((s) => {
				defs = s.statuses;
				waitingOptions = s.waiting_for ?? [];
			})
			.catch(() => {});
	});

	// A different person or call starts a fresh form; the focus goes into it. Keyed on the ids, not
	// the objects: the page reloads the same person after a meeting is booked from this form, and
	// that must not wipe what the rep chose (the booked meeting, the remark).
	const personId = $derived(person.id);
	const callId = $derived(pending?.callId);
	$effect(() => {
		void personId;
		void callId;
		chosen = null;
		input = { ...EMPTY_INPUT };
		bookedAt = null;
		bookedEmail = null;
		later = false;
		// "Change" has the entry's own note (filled below) and no draft.
		const kept = untrack(() => (editing ? '' : readNoteDraft(personId)));
		remark = kept;
		restored = kept.trim() !== '';
		callBackOpen = false;
		callBackDay = '';
		actionOpen = false;
		noteOpened = kept.trim() !== '';
		error = '';
		emailTyped = '';
		emailRefused = false;
		emailPressed = false;
		untrack(() => (picked = firstPick()));
		void tick().then(() => heading?.focus());
	});
	$effect(() => {
		void form;
		chosen = null;
		later = false;
		untrack(() => (input.keepNext = null));
	});
	// "Change": the form opens with the entry's own outcome, note and follow-up (review 8.6), once
	// the statuses are known. Read again after the form above is reset (Answered / No answer).
	let remarkFor = '';
	$effect(() => {
		const e = editing;
		const f = form;
		if (!e || defs.length === 0) return;
		untrack(() => {
			if (remarkFor !== e.entryId) {
				remarkFor = e.entryId;
				remark = e.remark ?? '';
			}
			if (f !== 'connected' || !e.status) return;
			const def = defs.find((d) => d.code === e.status);
			if (!def) return;
			chosen = def;
			input = {
				...EMPTY_INPUT,
				followUpOn: e.followUpOn ?? '',
				followUpTime: e.followUpTime?.slice(0, 5) ?? '',
				reason: e.reason ?? '',
				// Change outcome on a meeting status starts from the lead's meeting (round 7, 1.2).
				...(def.lane === 'meeting' ? meetingPrefill(person.meeting_at, zone) : {})
			};
		});
	});
	/** What the form held right after "Change" filled it in: only a change from that is unsaved
	 *  (integration of lane A's prefill with lane E's guard). */
	const snapshotNow = () => JSON.stringify([chosen?.code ?? null, $state.snapshot(input), remark.trim(), later, picked, emailTyped.trim()]);
	let filledAs = $state<string | null>(null);
	$effect(() => {
		const e = editing;
		void form;
		void defs.length;
		if (!e) return;
		// Runs after the fill above (effects run in order): note what it set.
		filledAs = untrack(snapshotNow);
	});
	/** Nobody has reached the lead yet and it is still worked: a miss is a try. The server's own
	 *  test (round 6, 8.4): a status whose misses count tries (`COUNTS_TRIES`) in an open lane. */
	const untouched = $derived(COUNTS_TRIES.includes(person.status) && person.lane !== 'closed');
	/** A closed lead nobody ever reached (Not contactable, No number found): "Call back on…" opens
	 *  it again at No response with that day, as B9 does for No response (round 6, area 1's 1.1). */
	const neverReached = $derived(person.lane === 'closed' && NEVER_REACHED.includes(person.status));
	/** This miss counts a try: an untouched lead, unless a miss this morning or afternoon (the lead's
	 *  own clock) already counted (D11). Only then does the heading say "attempt N". */
	const countsTry = $derived(untouched && !(person.tries > 0 && missedThisHalfDay(person.last_call, person.zone || repZone.zone)));
	/** The try a miss saved now counts as, for the heading's "attempt N" ('' when it counts none). */
	const attempt = $derived(!editing && pending && form === 'no_answer' && countsTry ? String(person.tries + 1) : '');
	/** A miss leaves a lead at No response, or sets a New or Fresh one to it (round 5, 8.2). */
	const nrWord = $derived(person.status === 'NR' ? 'Stays at' : 'Set to');
	/** The lead's status by its name ("Discovery call done"), for the no-answer line. */
	const statusName = $derived(person.status_label || defs.find((d) => d.code === person.status)?.label || person.status);
	/** What a miss saved now does, in words, and which of the lines it is (`data-line`). */
	// Round 7, 1.8: while "Call back on…" is open the line speaks of the day being picked, not of
	// the next try the server would set without one.
	const noAnswer = $derived.by((): { line: string; text: string } => {
		const day = callBackOpen;
		if (person.lane === 'closed') {
			if (!day) return { line: 'closed-stays', text: 'The status stays as it is. No try is counted.' };
			if (neverReached) return { line: 'closed-to-nr', text: 'Reopens at No response; you call back on the day you pick, as try 1.' };
			return { line: 'closed-to-cb', text: 'Reopens as Call back; you call back on the day you pick. No try is counted.' };
		}
		if (!untouched) {
			return day
				? { line: 'qualified-day', text: `Stays at ${statusName}; you call back on the day you pick. No try is counted.` }
				: { line: 'qualified-stays', text: 'The status stays as it is. No try is counted.' };
		}
		return day
			? { line: 'untouched-day', text: `${nrWord} No response; you call back on the day you pick. The try counts once per morning or afternoon. On the last try the lead is parked, or moved to another rep the first time.` }
			: { line: 'untouched-retry', text: `${nrWord} No response, and the next try is set for you. A second miss this morning or afternoon is not counted again.` };
	});
	// The "Call back on…" choice of the no-answer form: a call-back on that day. The server keeps a
	// lead nobody has reached at No response with that day (B9, owner 25 Dec: the try counts, no
	// retry is planned, it still parks); a qualified lead keeps its status and gets only the day
	// (round 4, 1.2: a miss never changes a qualified lead's status).
	$effect(() => {
		if (form === 'no_answer' && callBackOpen) {
			chosen = callBackDay ? (defs.find((d) => d.code === 'CB') ?? null) : null;
			input = { ...EMPTY_INPUT, followUpOn: callBackDay };
		}
	});

	const quick = $derived(quickStatuses(defs));
	const more = $derived(moreStatuses(defs).filter((d) => !quick.some((q) => q.code === d.code)));
	const keys = $derived(statusKeys(quick.length));
	// The More list says the status chosen from it ("Mail brochure"), so the rep sees what Save
	// sets; a status from the buttons leaves it on "More…" (UI review, 23 Dec).
	$effect(() => {
		const code = chosen?.code;
		moreValue = code && more.some((d) => d.code === code) ? code : '';
	});
	const needsDetail = $derived(
		chosen !== null && (chosen.needs_follow_up || chosen.lane === 'meeting')
	);
	const isCallBack = $derived(chosen?.code === 'CB');
	const built = $derived(chosen ? buildStatusBody(chosen, $state.snapshot(input), person.status, zone) : null);
	// Mail brochure and Meeting scheduled need the client's email: asked here when the lead has none.
	const email = $derived(
		emailStep({ code: form === 'connected' ? chosen?.code : null, email: person.email, bounced: person.email_bounced, typed: emailTyped, refused: emailRefused, booked: bookedEmail })
	);
	/** The status a miss sets when nothing is chosen (the server's `may_auto_no_response`). */
	const missDef = $derived.by(() => {
		const from = editing ? editing.before?.status : person.status;
		return from && ['UNKNOWN', 'NR', 'FU'].includes(from) ? (defs.find((d) => d.code === 'NR') ?? null) : null;
	});
	const dayOn = (at: Date, z: string) => halfDay(at, z)?.slice(0, 10) ?? today;
	const statusBody = $derived<SetStatusBody | null>(built && built.ok ? (email.send ? { ...built.body, email: email.send } : built.body) : null);
	// Later today lets the server choose the time; it is a call-back, so only with CB.
	const laterNow = $derived(later && isCallBack);
	/** Leaving the meeting status with a booked meeting ahead: Keep or Cancel is said first. */
	const leaving = $derived(form === 'connected' && chosen !== null && needsCancelChoice(person, chosen, new Date()));
	let meetingChoice = $state<'' | 'keep' | 'cancel'>('');
	let leaveCheck = $state<LeaveCheck | null>(null);
	/** The odd-hour question on a meeting time saved without booking: the instant asked about, and
	 *  the one the rep said to keep. */
	let askedAt = $state('');
	let keptAt = $state('');
	/** What that save went on to (Call again, WhatsApp). */
	let askedAfter: (() => void) | undefined;
	/** "Save without booking" was pressed and waits for a yes. */
	let unbookedAsk = $state(false);
	const oddNow = $derived(
		form === 'connected' && chosen?.lane === 'meeting' && !bookedAt && !person.meeting_id
			? oddMeetingAsk(input.meetingDay, input.meetingTime, person.zone, repZone.zone, new Date())
			: null
	);
	const oddShown = $derived(oddNow && oddNow.at === askedAt ? oddNow : null);
	// Ids and codes, not the objects: a live reload of the lead must not clear the answer.
	const chosenCode = $derived(chosen?.code);
	$effect(() => {
		void chosenCode;
		void personId;
		untrack(() => {
			meetingChoice = '';
			askedAt = '';
			keptAt = '';
			unbookedAsk = false;
		});
	});
	const choiceMissing = $derived(leaving && leaveHeld(leaveCheck, meetingChoice));
	const ready = $derived(!undecided && email.ok && !choiceMissing && saveReady({ form, hasStatus: statusBody !== null, later: laterNow, saving }));
	// The words beside a greyed Save and next. Not drawn while the same sentence is the error under
	// the form (pressing the greyed button says it there), so it is never twice on the page.
	const why = $derived(
		undecided && !saving
			? 'Say how the call went first.'
			: saveWhy({ form, ready, saving, missing: built && !built.ok && !laterNow ? MISSING_TEXT[built.error] : !email.ok ? email.why : choiceMissing ? leaveWhy(leaveCheck) : null })
	);
	// One main action (round 3, ui #5: Save and Book meeting were two strong buttons, and on a phone
	// Book meeting was cut by the foot): with a meeting status ready, no meeting booked yet and the
	// rep's Google calendar connected, Save reads "Save and book" and opens the booking; once booked
	// (and its window closed) the outcome saves. "Save without booking" sets the status alone. With
	// no calendar connected Save saves, as before (the booking window would only ask to connect).
	let calendar = $state<boolean | null>(null);
	$effect(() => {
		if (chosen?.lane !== 'meeting' || calendar !== null) return;
		void api(fetch, '/api/sales/google')
			.then((r) => (r.ok ? (r.json() as Promise<{ state?: string }>) : null))
			.then((g) => (calendar = g?.state === 'connected'))
			.catch(() => (calendar = false));
	});
	/** A booking still follows from this form: the remarks go on the client's invitation. */
	const invites = $derived(!bookedAt && !person.meeting_id);
	const bookFirst = $derived(why === '' && ready && !editing && calendar === true && chosen?.lane === 'meeting' && !bookedAt && !person.meeting_id);
	/** What saving does to the lead's next action: kept or cleared (the owner, 29 Dec). A changed
	 *  outcome starts from the lead as it was before it. */
	const nextLine = $derived.by(() => {
		const lead = editing ? editing.before : person;
		const def = form === 'no_answer' ? (chosen ?? missDef) : chosen;
		if (!lead || undecided || (form === 'connected' && !def)) return null;
		const at = editing?.at ? new Date(editing.at) : new Date();
		const leadZone = person.zone || zone;
		const lastTry = editing?.before?.last_try_at;
		return nextActionLine({
			lead,
			def,
			how: form === 'no_answer' ? 'miss' : editing ? 'edit' : pending ? 'answered' : 'log',
			today: dayOn(at, leadZone),
			repeatMiss: editing
				? (editing.before?.tries ?? 0) > 0 && !!lastTry && halfDay(new Date(lastTry), leadZone) === halfDay(at, leadZone)
				: person.tries > 0 && missedThisHalfDay(person.last_call, leadZone),
			choice: input.keepNext,
			// "Save and book": the booking itself replaces the next action, so there is no switch.
			booksFirst: bookFirst,
			meeting: { day: input.meetingDay, today, was: person.meeting_at ? wallClock(person.meeting_at, zone).day : '' }
		});
	});
	/** What Save sends: the chosen status, or a miss's own, with the line's choice. */
	const sentStatus = $derived<SetStatusBody | null>(
		statusBody ? withKeep(statusBody, nextLine) : form === 'no_answer' && !chosen && missDef && nextLine ? withKeep({ code: missDef.code }, nextLine) : null
	);
	let bookOpen = $state(false);
	/** Save and book was pressed: the outcome saves once the meeting is booked and its window shut. */
	let saveAfterBook = $state(false);
	$effect(() => {
		if (saveAfterBook && bookedAt && !bookOpen) {
			saveAfterBook = false;
			void save();
		}
	});
	$effect(() => {
		// The window was closed without booking: nothing is saved.
		if (saveAfterBook && !bookOpen && !bookedAt) saveAfterBook = false;
	});
	const saveText = $derived(bookFirst ? 'Save and book' : saveLabel({ editing: !!editing, queued: !!queueNext }));
	const whyShown = $derived(why !== '' && why !== error);
	const dirty = $derived(
		editing ? filledAs !== null && snapshotNow() !== filledAs : chosen !== null || remark.trim() !== '' || later || (input.keepNext ?? null) !== null
	);
	$effect(() => {
		isDirty = dirty;
	});
	// Lane E hook-up (1.1): a half-logged outcome asks before a link, Back or a reload loses it.
	// `justSaved` lets the move to the next lead after a save through.
	let justSaved = false;
	$effect(() => {
		void person.id;
		void dirty;
		justSaved = false;
	});
	useUnsaved(() => dirty && !saving && !justSaved, 'The outcome you started is not saved yet.');

	const mainPhone = $derived(person.phones.find((p) => p.is_main) ?? person.phones[0]);
	const personRef = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out,
		zone: person.zone,
		calls_from: person.calls_from
	});
	const phoneRef = $derived(mainPhone && { id: mainPhone.id, e164: mainPhone.e164, is_main: mainPhone.is_main, valid: mainPhone.valid });
	const wa = $derived(phoneRef ? whatsappItem(personRef, phoneRef) : null);

	function pick(def: StatusDef) {
		// Booked from this form, or booked already on the meeting line: only a meeting status keeps
		// the lead and the calendar in step (the keys 1 to 6 come here too). A meeting booked before
		// is asked about instead (Keep or Cancel); onboarding has no such question, so it is refused.
		const choice = statusChoice(def.code, person.company_id);
		const refused = bookedPick(bookedAt, def) ?? (choice !== 'status' ? meetingBookedPick(person.meeting_id, person.meeting_at, def, zone) : null);
		if (refused) {
			error = refused;
			return;
		}
		if (choice !== 'status') {
			chosen = null;
			error = choice === 'no_company' ? ONBOARD_TEXT.no_company : '';
			if (choice === 'onboard') onboarding = person.company_id ?? null;
			return;
		}
		chosen = def;
		// A status that needs a follow-up starts from the lead's next action still to come, so a
		// plan is kept unless the rep changes it (CRM feedback, 14 Dec).
		const planned = def.needs_follow_up && person.follow_up_on && person.follow_up_on >= today;
		input = planned
			? {
					...EMPTY_INPUT,
					followUpOn: person.follow_up_on ?? '',
					followUpTime: person.follow_up_time?.slice(0, 5) ?? '',
					action: person.follow_up_action ?? 'call',
					waitingFor: person.waiting_for ?? ''
				}
			: { ...EMPTY_INPUT };
		// A meeting already booked from this form keeps its day and time; else the lead's own
		// meeting time is the start (round 7, 1.2: the pickers started empty and a retyped time
		// overwrote it). A booked meeting's row is read-only (it moves on the meeting line).
		if (def.lane === 'meeting' && bookedAt) {
			const w = wallClock(bookedAt, zone);
			input.meetingDay = w.day;
			input.meetingTime = w.time;
		} else if (def.lane === 'meeting') {
			Object.assign(input, meetingPrefill(person.meeting_at, zone));
		}
		later = false;
		error = '';
		// The meeting's day, time and Book meeting come into view under the choices (UI audit, 23 Dec:
		// on a phone they were in a tiny scroll area under Save).
		if (def.lane === 'meeting') void tick().then(() => root?.querySelector<HTMLElement>('[data-testid="status-detail"]')?.scrollIntoView({ block: 'nearest' }));
	}

	/** Booked from this form: the meeting status with the booking's day and time (the chosen
	 *  meeting status is kept), fixed from now on. */
	function booked(m: { at: string; email?: string | null }) {
		bookedAt = m.at;
		bookedEmail = m.email ?? null;
		emailRefused = false;
		const b = bookedMeeting(defs, input, m.at, zone, chosen);
		if (b) {
			chosen = b.def;
			input = b.input;
		}
	}
	/** Save pressed while the email box still waits: the box is marked and the focus (and the view)
	 *  goes to it; the reason stays beside Save, read with the box. No message at the form's foot:
	 *  it scrolled the form down, away from the box (UI review, 23 Dec). */
	function toEmailBox() {
		emailPressed = true;
		document.getElementById(`outcome-email-${person.id}`)?.focus();
	}
	function pickMore(code: string) {
		const def = defs.find((d) => d.code === code);
		if (def) pick(def);
		// Not taken (Company onboarded opens onboarding instead): the list goes back to "More…".
		if (chosen?.code !== code) moreValue = '';
	}
	/** T and L work before any status is chosen: they mean a call-back on that day. */
	function followStatus(): boolean {
		if (chosen?.needs_follow_up) return true;
		const cb = defs.find((d) => d.code === 'CB');
		if (!cb) return false;
		pick(cb);
		return chosen !== null;
	}
	function chip(c: { date: string; later: boolean }) {
		if (!followStatus()) return;
		input.followUpOn = c.date;
		input.followUpTime = '';
		later = c.later && chosen?.code === 'CB';
	}
	function keepNote() {
		if (editing) return;
		if (!remark.trim()) restored = false;
		keepNoteDraft(person.id, remark);
	}
	function setDay(d: string) {
		input.followUpOn = d;
		later = false;
	}

	/** Save and next. `after` runs once saved instead of moving to the next lead. A meeting still to
	 *  book is booked first (Save and book), unless `unbooked` (Save without booking). */
	async function save(after?: () => void, unbooked = false) {
		if (saving) return;
		// The lead this outcome is for: a reload or a move on mid-save never changes where it goes.
		const id = person.id;
		if (bookFirst && !after && !unbooked) {
			saveAfterBook = true;
			bookOpen = true;
			return;
		}
		if (undecided) {
			if (!after) error = 'Say how the call went first: Answered or No answer.';
			return;
		}
		if (!after && !ready) {
			if (built && !built.ok) error = MISSING_TEXT[built.error];
			else if (!email.ok) toEmailBox();
			else if (choiceMissing) error = leaveWhy(leaveCheck);
			else if (form === 'connected') error = PEOPLE_MESSAGES.status_required;
			return;
		}
		error = '';
		if (built && !built.ok && !laterNow) {
			error = MISSING_TEXT[built.error];
			return;
		}
		if (!email.ok) {
			toEmailBox();
			return;
		}
		// A meeting time already past is refused; an odd hour, or a next action outside working
		// hours, is asked about once (round 7, 1.3).
		if (form === 'connected' && chosen && !laterNow) {
			// A meeting time saved without booking, at an odd hour: asked in place (the buttons go on).
			if (oddNow && (keptAt !== oddNow.at || !oddNow.keep)) {
				askedAt = oddNow.at;
				askedAfter = after;
				return;
			}
			const check = saveCheck(chosen, $state.snapshot(input), zone, new Date(), person.zone, !!bookedAt || !!person.meeting_id);
			if (check.refuse) {
				error = check.refuse;
				return;
			}
			if (check.ask && !(chosen.lane === 'meeting' && !bookedAt && !person.meeting_id) && !(await confirmAction({ title: 'Check the time', body: check.ask, confirmLabel: 'Save anyway', cancelLabel: 'Change' }))) return;
			if (person.id !== id) return;
		}
		saving = true;
		// Read before the save reloads the lead.
		const found = leaveCheck && typeof leaveCheck !== 'string' ? leaveCheck.booking : null;
		const toCancel = leaving && meetingChoice === 'cancel' && found?.mine ? found.id : null;
		if (editing) {
			// Change your latest outcome in place (the server puts the lead back, then applies this).
			const body: Record<string, unknown> = {};
			if (editing.kind === 'call') body.connected = form === 'connected';
			if (sentStatus) body.status = sentStatus;
			// A logged status change has no note of its own (its note is a separate entry): the Note
			// field is not drawn for it, and no text is sent (review finding 5).
			if (editing.kind === 'call' && remark.trim()) body.text = remark.trim();
			const r = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/sales/timeline/${editing.entryId}`, body), {
				done: 'Outcome changed',
				messages: { ...PEOPLE_MESSAGES, cannot_edit: 'This can no longer be changed: something happened on this lead since.' }
			});
			if (r.status === 'ok' && toCancel) await cancelMeeting(mutator, toCancel);
			saving = false;
			if (r.status === 'ok') {
				onclose?.();
				void invalidateAll();
			} else if (r.status === 'error') error = r.message;
			return;
		}
		onsave?.(id);
		const plan = savePlan({
			pending,
			form,
			status: laterNow ? null : sentStatus,
			later: laterNow,
			remark,
			today
		});
		let to: string | null | undefined;
		let ok = false;
		if (plan.kind === 'wrapup' && pending) {
			const r = await mutator.run<WrapUpResult>(
				() => sendJson(fetch, 'POST', `/api/sales/people/${pending.personId}/wrap-up`, plan.body),
				{
					done: (d) =>
						closedNoMobileText(d) ??
						(laterNow && d
							? laterTodayText({ follow_up_on: d.follow_up_on ?? null, follow_up_time: d.follow_up_time ?? null }, new Date(), zone)
							: form === 'no_answer' && d
								? comesBackText(d, zone) || (d.follow_up_on ? backOnListText(d, today) : 'Call saved')
								: 'Call saved'),
					messages: PEOPLE_MESSAGES,
					onOk: (d) => {
						keepNoteDraft(id, '');
						to = d?.next_person_id ? `/sales/people/${d.next_person_id}` : null;
					}
				}
			);
			ok = r.status === 'ok';
			if (r.status === 'error') failed(r.code ?? '', r.message);
			// Saved already (a double click, a retry): nothing is left to wrap up.
			if (r.status === 'error' && r.code === 'already_wrapped_up') wrapUp.close();
		} else if (plan.kind === 'manual') {
			// One request: the status with its note, or the note alone. Both are saved or neither.
			const r = plan.status
				? await mutator.run<PersonDetail>(() => sendJson(fetch, 'POST', `/api/sales/people/${id}/status`, plan.status), {
						// When the lead is back on the list (round 3, sdr #5), from the saved lead.
						done: (d) => closedNoMobileText(d) ?? backOnListText(d ?? {}, today),
						messages: PEOPLE_MESSAGES,
						onOk: () => keepNoteDraft(id, '')
					})
				: plan.note
					? await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${id}/notes`, { text: plan.note }), {
							messages: PEOPLE_MESSAGES,
							onOk: () => keepNoteDraft(id, '')
						})
					: null;
			ok = r === null || r.status === 'ok';
			if (r?.status === 'error') failed(r.code ?? '', r.message);
		}
		if (ok && toCancel) {
			justSaved = true;
			await cancelMeeting(mutator, toCancel);
		}
		// Outside the calling queue the page stays (the button says "Save", review 8.6).
		if (!queueNext) to = null;
		else if (ok && !after) to = await queueNext(id);
		saving = false;
		if (!ok) return;
		justSaved = true;
		if (person.id === id) restored = false;
		// Only the outcome this form saved: a call to another lead still waiting stays waiting.
		if (pending || wrapUp.pending?.personId === id) wrapUp.close();
		if (after) return after();
		if (to) void goto(to);
		else {
			onclose?.();
			void invalidateAll();
		}
	}

	function failed(code: string, message: string) {
		error = refusalText(code) ?? message;
		// The lead has no email on the server's side: the box shows, what was chosen stays.
		if (code === 'email_required') emailRefused = true;
		const d = afterRefusal(
			{ code: chosen?.code ?? null, remark, followOn: input.followUpOn, followTime: input.followUpTime, later },
			code
		);
		if (d.code === null && chosen) {
			// The status is gone: unpick it, keep the rest, and read the list again.
			chosen = null;
			void loadStatuses(fetch, true).then((s) => (defs = s.statuses)).catch(() => {});
		}
	}

	/** "Use 2:00 PM" or "Keep 2:00 AM": the rep's answer, and the save goes on. */
	function useLater(ask: OddMeeting) {
		if (!ask.use) return;
		input.meetingTime = ask.use.time;
		keptAt = ask.use.at;
		void save(askedAfter, true);
	}
	function keepTime(ask: OddMeeting) {
		keptAt = ask.at;
		void save(askedAfter, true);
	}

	/** Save, then call again. Outside the lead's calling hours it asks first; "Not now" saves
	 *  nothing and calls nobody. */
	async function callAgain() {
		if (!phoneRef) return;
		const who = personRef;
		const number = phoneRef;
		if (!(await askCallingHours(who))) return;
		void save(() => callItem(who, number).run());
	}
	/** "Call from my phone" was cancelled: close the outcome, write nothing. */
	function didntCall() {
		wrapUp.close();
		onclose?.();
	}
	/** "Call back on…" opened or closed. Closed, the day picked in it goes too (round 4, ux #1): Save,
	 *  Call again and WhatsApp then save the plain miss the line describes. */
	function toggleCallBack() {
		callBackOpen = !callBackOpen;
		if (callBackOpen) return;
		callBackDay = '';
		chosen = null;
		input = { ...EMPTY_INPUT };
	}
	/** Why WhatsApp can't be used for this lead (opted out, do not contact, no usable number). */
	const waWhy = $derived(!wa ? "Can't use WhatsApp here. No mobile number." : wa.disabled && wa.reason ? `Can't use WhatsApp here. ${wa.reason}.` : '');
	function whatsappInstead() {
		// Greyed: nothing is saved and the reason is said (round 4, ux #3: the miss was saved and
		// counted before the WhatsApp tab said it was not possible).
		if (!wa || wa.disabled) {
			error = waWhy;
			return;
		}
		void save(() => (onwhatsapp ? onwhatsapp() : wa.run()));
	}

	const isText = (t: EventTarget | null) =>
		t instanceof HTMLElement &&
		(t instanceof HTMLTextAreaElement ||
			(t instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'submit'].includes(t.type)) ||
			t.isContentEditable ||
			t.getAttribute('role') === 'combobox' ||
			t.getAttribute('aria-haspopup') === 'listbox');

	function onkey(e: KeyboardEvent) {
		if (!root || !(e.target instanceof Node) || !root.contains(e.target)) return;
		if (e.key === 'Escape') {
			if (e.defaultPrevented) return;
			if (escapeAction({ pending: pending !== null, dirty }) === 'ignore') e.preventDefault();
			else onclose?.();
			return;
		}
		// Enter saves when a status is chosen and the focus is on the chosen status or the form
		// itself: on any other button, another status's included, Enter presses that button.
		const t = e.target as HTMLElement;
		const status = t.closest('[data-status]');
		const focus = status
			? status.getAttribute('aria-pressed') === 'true'
				? 'chosen'
				: 'status'
			: t.closest('button, a, [role="combobox"], [role="option"], [role="menuitem"], select, summary') !== null
				? 'control'
				: 'form';
		const enterSaves = enterSavesAt(focus, form === 'connected' && (chosen !== null || laterNow));
		const a = outcomeKey(e, isText(e.target), enterSaves);
		if (!a) return;
		// Nothing is saved or chosen by a key until the rep has said how the call went.
		if (undecided) return;
		e.preventDefault();
		if (a.type === 'save') void save();
		else if (form !== 'connected') return;
		else if (a.type === 'status') {
			const def = quick[a.index];
			if (def) pick(def);
		} else if (a.type === 'tomorrow') chip(chips[1]);
		else chip(chips[0]);
	}

	/** Close (the X, the phone sheet's Close): asks first when something was typed, as Escape
	 *  never closes then (audit 23 Dec). */
	async function closeAsked() {
		if (closeAction({ pending: pending !== null, dirty }) === 'ask' && !(await askToClose('The outcome you started is not saved yet.'))) return;
		onclose?.();
	}

	const showBrochure = $derived(!!onemailbrochure && (brochure.ready || !!brochure.href));
	const times = $derived(timeOptions([input.followUpTime].filter(Boolean)));
	const meetingTimes = $derived(meetingTimeOptions([input.meetingTime].filter(Boolean)));

	/** In a phone's sheet the foot sticks to the sheet's bottom: a field or button scrolled to stops
	 *  above it (the sheet's scroll padding is the foot's height), never under it. */
	function footRoom(node: HTMLElement) {
		const sheet = bare ? node.closest<HTMLElement>('.ui-dialog') : null;
		if (!sheet) return;
		const sizes = new ResizeObserver(() => {
			sheet.style.scrollPaddingBottom = `${Math.ceil(node.getBoundingClientRect().height) + 8}px`;
		});
		sizes.observe(node);
		return {
			destroy() {
				sizes.disconnect();
				sheet.style.removeProperty('scroll-padding-bottom');
			}
		};
	}
</script>

<svelte:window onkeydown={onkey} />

<OnboardFor bind:companyId={onboarding} ondone={() => (chosen = null)} />

{#snippet noteUnsaved()}
	{#if restored && !editing}
		<span class="unsaved" role="status" data-testid="outcome-note-unsaved">Not saved yet: press {saveText}</span>
	{/if}
{/snippet}

<section class="form" class:bare bind:this={root} data-toast-clear aria-labelledby="outcome-h" data-testid="outcome-form">
	<div class="top">
		<!-- `data-attempt`: the try this miss counts as ("" when none), for the tests (round 7, 1.9). -->
		<h2 id="outcome-h" tabindex="-1" bind:this={heading} class:sr-only={bare} data-attempt={attempt}>
			{#if editing}
				Change this outcome
			{:else if undecided}
				Calling {person.name}…
			{:else if pending && form === 'no_answer'}
				<!-- "attempt N" only when this miss is a try (round 6, 8.4: a closed or qualified lead, or a
				     second miss this half-day, showed an attempt that was never counted). -->
				{noAnswerHeading(person.name, attempt ? Number(attempt) : null)}
			{:else if pending}
				Call ended · {person.name}
			{:else}
				Log an outcome
			{/if}
		</h2>
		{#if dialled && !editing}
			<div class="dialled" data-testid="dialled">
				<!-- Grouped to read (round 3, ui #72); Copy copies the number as dialled. -->
				<span class="number" data-testid="dialled-number">{groupNumber(dialled)}</span>
				<button type="button" class="btn quiet small" onclick={copyNumber} data-testid="dialled-copy">Copy</button>
			</div>
		{/if}
		{#if !pending && onclose && !bare}
			<button type="button" class="btn quiet icon" aria-label="Close" title="Close" onclick={closeAsked} data-testid="outcome-close"><Icon path={CLOSE} /></button>
		{/if}
	</div>

	<div class="middle">
		{#if undecided && !editing}
			<p class="line" role="status">{dialled ? 'Dial it on your phone. ' : ''}When the call ends, say how it went.</p>
		{/if}
		{#if (pending || editing) && kind === 'either'}
			<div class="toggle" role="group" aria-label="How did the call end?">
				<button type="button" class="btn quiet choice" aria-pressed={picked === 'connected'} onclick={() => (picked = 'connected')} data-testid="toggle-connected">Answered</button>
				<button type="button" class="btn quiet choice" aria-pressed={picked === 'no_answer'} onclick={() => (picked = 'no_answer')} data-testid="toggle-no-answer">No answer</button>
			</div>
		{/if}

		{#if undecided}
			<!-- Nothing else until Answered or No answer is chosen. -->
		{:else if form === 'no_answer'}
			<!-- What the save does (round 3, sdr #7: a qualified lead's miss is not a try). Round 4, 3.4: a
			     qualified lead keeps its status (1.2); a lead nobody has reached still moves on at its last
			     try, a day picked or not (B9). Round 5, 8.2: a closed lead counts no try and reopens as Call
			     back only with a day (the server's rule); a new lead is set to No response. Round 6, 8.4:
			     a closed lead nobody reached reopens at No response with the day (area 1's 1.1); which
			     line shows is in `data-line`, for the tests. -->
			<p class="line" data-testid="no-answer-line" data-line={noAnswer.line}>{noAnswer.text}</p>
			{#if callBackOpen}
				<!-- Named, and the date box at the kit's date width (round 7, 1.8: unlabelled chips and a
				     930 px box at 1280). -->
				<div class="row" role="group" aria-labelledby="callback-label-{person.id}" data-testid="callback">
					<span class="label" id="callback-label-{person.id}">Call back on</span>
					<div class="chips">
						{#each chips.filter((c) => !c.later) as c (c.id)}
							<button type="button" class="btn quiet small choice" aria-pressed={callBackDay === c.date} onclick={() => (callBackDay = c.date)} data-testid="chip-{c.label}">{c.label}</button>
						{/each}
						<div class="date"><DatePicker bind:value={callBackDay} label="Call back on" min={today} {today} placeholder="Pick" testid="callback-date" /></div>
					</div>
				</div>
			{/if}
			<!-- The note goes with a no-answer too: one card for the call (CRM feedback, 14 Dec). -->
			<label class="remark"
				>Note
				<textarea class="input" class:draft={restored && !editing} rows="2" bind:value={remark} oninput={keepNote} maxlength="4000" data-testid="wrapup-remark"></textarea>
			</label>
			{@render noteUnsaved()}
		{:else}
			<p class="ask" id="what-happened">What happened?</p>
			<div class="statuses" role="group" aria-labelledby="what-happened" data-testid="status-picker">
				{#each quick as d, i (d.code)}
					<button
						type="button"
						class="btn quiet status choice"
						aria-pressed={chosen?.code === d.code}
						data-testid="status-{d.code}"
						data-status={d.code}
						onclick={() => pick(d)}
					>
						{#if keys[i]}<kbd class="num" aria-hidden="true">{keys[i]}</kbd>{/if}
						<span class="name" title={keys[i] ? `${d.label} (${keys[i]})` : d.label}>{d.label}</span>
					</button>
				{/each}
			</div>
			{#if more.length}
				<div class="more">
					<Select
						bind:value={moreValue}
						label="More statuses"
						placeholder="More…"
						options={more.map((d) => ({ value: d.code, label: d.label }))}
						onValueChange={pickMore}
						testid="status-more"
					/>
				</div>
			{/if}
			<!-- A meeting status says what it still needs once, beside Save (UI round 2, no. 7: "Pick the
			     meeting day below." and "Pick the day and time of the meeting." both showed). -->
			<!-- Only a close says more than the words beside Save: a day to pick is said there, once. -->
			{#if chosen && chosen.lane === 'closed' && statusNote(chosen)}
				<p class="consequence" data-testid="status-note">{statusNote(chosen)}</p>
			{/if}
			{#if email.ask}
				<EmailNeeded bind:value={emailTyped} bounced={!!person.email_bounced} label={emailLabel(chosen?.label)} invalid={emailPressed && !email.ok} id="outcome-email-{person.id}" testid="outcome-email" describedby={whyShown ? 'wrapup-why' : undefined} />
			{/if}

			{#if chosen && needsDetail}
				<div class="detail" data-testid="status-detail">
					{#if chosen.needs_follow_up}
						<div class="row" role="group" aria-label="Next action">
							<span class="label">Next action</span>
							<div class="chips">
								{#each chips as c, i (c.id)}
									<!-- Compact, as the statuses and the buttons under Save (round 5, 8.6: three heights). -->
									<button
										type="button"
										class="btn quiet small choice"
										aria-pressed={c.later ? laterNow : !later && input.followUpOn === c.date}
										data-testid="chip-{c.label}"
										onclick={() => chip(c)}
										title={i < 2 ? `${c.label} (${i === 0 ? 'L' : 'T'})` : undefined}
									>
										{c.label}
										{#if i < 2}<kbd class="hint" aria-hidden="true">{i === 0 ? 'L' : 'T'}</kbd>{/if}
									</button>
								{/each}
								<!-- The date and the time on one row. -->
								<div class="when">
									<div class="day">
										<DatePicker value={input.followUpOn} onValueChange={setDay} label="Next action day" min={today} {today} placeholder="Pick a date" />
									</div>
									{#if !laterNow}
										<div class="time">
											<Select bind:value={input.followUpTime} label="Next action time" placeholder="Any time" options={times} testid="follow-up-time" />
										</div>
									{/if}
								</div>
							</div>
						</div>
						<!-- Each label on top, as Next action and Note (round 5, 8.6: Do and Waiting for had theirs at
						     the side, and WhatsApp wrapped alone). -->
						{#if actionOpen}
							<NextActionFields stack bind:action={input.action} bind:waitingFor={input.waitingFor} options={waitingOptions} />
						{:else}
							<p class="folded">
								Next: {ACTION_LABEL[input.action ?? 'call']}{input.waitingFor?.trim() ? ` · waiting for ${waitingWords(input.waitingFor.trim())}` : ''} ·
								<button type="button" class="change" aria-label="Change what to do and what it waits for" onclick={() => (actionOpen = true)} data-testid="next-action-change">change</button>
							</p>
						{/if}
					{/if}
					{#if chosen.lane === 'meeting'}
						<div class="row">
							<span class="label">Meeting</span>
							<div class="chips">
								{#if bookedAt}
									<span class="booked" data-testid="meeting-booked">Booked: {whenText(input.meetingDay, input.meetingTime)}, with a Meet link</span>
								{:else if person.meeting_id && person.meeting_at}
									<!-- Booked already: read-only, moved on the meeting line (round 7, 1.2). -->
									<span class="booked" data-testid="meeting-booked-line">{bookedLine(person.meeting_at, zone)}</span>
								{:else}
									<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} {today} placeholder="Pick day" />
									<div class="time">
										<Select bind:value={input.meetingTime} label="Meeting time" placeholder="Time" options={meetingTimes} typed={typedMeetingTime} testid="meeting-time" />
									</div>
								{/if}
								<!-- Mounted while the meeting status is chosen, so its "Meeting booked" window stays
								     open after booking; its button goes once booked. Save and book opens it too. -->
								<BookMeeting personId={person.id} button={!bookedAt && !person.meeting_id} bind:open={bookOpen} day={input.meetingDay} time={input.meetingTime} remarks={input.meetingRemarks} email={emailTyped} onbooked={booked} />
								</div>
								</div>
								<!-- The client reads it while a booking follows (round 3, priv #1): a real label says so.
								     Booked already, the words stay with the studio (round 5, 8.3); the invitation takes
								     1,000 characters, so the box does too. -->
								<label class="remark"
								>{invites ? "Remarks · goes on the client's invitation" : 'Meeting notes (studio only)'}
								<input class="input" bind:value={input.meetingRemarks} maxlength="1000" data-testid="meeting-remarks" />
								</label>
								{/if}
				</div>
			{/if}

			{#if leaving}
				{#key `${personId} ${chosenCode}`}
					<LeaveMeeting {personId} meetingId={person.meeting_id} {zone} bind:check={leaveCheck} bind:choice={meetingChoice} />
				{/key}
			{/if}

			{#if editing?.kind !== 'status'}
				<label class="remark" class:opened={noteOpened}
					>Note
					<textarea class="input" class:draft={restored && !editing} rows="2" bind:value={remark} oninput={keepNote} onfocus={() => (noteOpened = true)} maxlength="4000" data-testid="wrapup-remark"></textarea>
				</label>
				{@render noteUnsaved()}
			{/if}
			<div class="extras" role="group" aria-label="Also, if you want">
				{#if showBrochure || extrasBook(chosen, bookedAt, person.meeting_id)}<span class="label">Also</span>{/if}
				{#if showBrochure}
					<!-- Greyed with the reason until the Brochure template has its PDF (review, 17 Dec);
					     hidden from those who cannot add it (29 Dec). -->
					<button
						type="button"
						class="btn quiet"
						aria-disabled={brochure.ready ? undefined : 'true'}
						aria-describedby={brochure.ready ? undefined : `brochure-why-${person.id}`}
						onclick={() => brochure.ready && onemailbrochure?.()}
						data-testid="email-brochure">Email the brochure</button
					>
					{#if brochure.why}
						{#if brochure.href}<a class="why" id="brochure-why-{person.id}" href={brochure.href} data-testid="brochure-why">{brochure.why}</a
							>{:else}<span class="why" id="brochure-why-{person.id}" data-testid="brochure-why">{brochure.why}</span>{/if}
					{/if}
				{/if}
				<!-- Always mounted (its window outlives the switch to the meeting status a booking makes);
				     its button steps aside while a meeting status waits for its own Book meeting. -->
				<BookMeeting personId={person.id} button={extrasBook(chosen, bookedAt, person.meeting_id)} email={emailTyped} onbooked={booked} />
			</div>
		{/if}
		{#if error}<FormMessage message={error} />{/if}
	</div>

	<div class="foot" use:footRoom>
		{#if whyShown}<span class="reason" id="wrapup-why">{why}</span>{:else if bookFirst}<span class="reason" id="book-first" data-testid="book-first">The invitation goes from the booking window; the outcome saves once it is booked.{#if input.meetingRemarks.trim()} Saved without booking, the remarks stay on the lead and are not sent.{/if}</span>{/if}
		{#if nextLine}<KeepNextAction line={nextLine} bind:keep={input.keepNext} />{/if}
		{#if unbookedAsk && bookFirst}
			<div class="unbooked" role="alert" data-testid="unbooked-ask">
				<p>Save without booking? No invite or reminders go to the client.</p>
				<div class="actions">
					<button type="button" class="btn quiet" onclick={() => ((unbookedAsk = false), void save(undefined, true))} data-testid="unbooked-save">Save without booking</button>
					<button type="button" class="btn" onclick={() => ((unbookedAsk = false), void save())} data-testid="unbooked-book">Book meeting</button>
				</div>
			</div>
		{/if}
		{#if oddShown}<OddHourAsk ask={oddShown} onuse={() => useLater(oddShown)} onkeep={() => keepTime(oddShown)} />{/if}
		<div class="actions">
			<button type="button" class="btn save" aria-disabled={!ready} aria-describedby={whyShown ? 'wrapup-why' : bookFirst ? 'book-first' : undefined} onclick={() => save()} title="{saveText} (Ctrl+Enter)" data-testid="wrapup-save">{saveText} <kbd>Ctrl+Enter</kbd></button>
			{#if bookFirst}
				<button type="button" class="btn text small" aria-describedby="book-first" onclick={() => (unbookedAsk = true)} data-testid="save-unbooked">Save without booking</button>
			{/if}
			{#if pending?.source === 'phone'}
				<!-- Chrome's "Open Phone?" does not tell the page whether Cancel was pressed, so the rep
				     says it: nothing is logged (CRM feedback, 14 Dec). Beside Save, not alone on a row
				     under the three other ways on (round 6, 8.5). -->
				<button type="button" class="btn quiet small didnt" disabled={saving} onclick={didntCall} data-testid="didnt-call">Didn't call</button>
			{/if}
			{#if form === 'no_answer' && !editing && !undecided}
				<!-- The three other ways on, in one row (round 3, ui #74: five full-width buttons on a phone). -->
				<div class="others" role="group" aria-label="Or">
					<button type="button" class="btn quiet small" aria-disabled={saving || !phoneRef} onclick={callAgain} data-testid="call-again">Call again</button>
					<!-- "WhatsApp", not "WhatsApp instead": the three fit one row in the desktop card (round 4, ui #10). -->
					<button type="button" class="btn quiet small" aria-disabled={saving || !!waWhy} aria-describedby={waWhy ? `wa-why-${person.id}` : undefined} title={waWhy || undefined} onclick={whatsappInstead} data-testid="whatsapp-instead">WhatsApp</button>
					<button type="button" class="btn quiet small choice" aria-pressed={callBackOpen} onclick={toggleCallBack} data-testid="call-back-on"><span>Call back<span class="on">{' '}on</span>…</span></button>
					{#if waWhy}<span class="sr-only" id="wa-why-{person.id}">{waWhy}</span>{/if}
				</div>
			{/if}
			{#if bare && !pending && onclose}
				<button type="button" class="btn quiet" onclick={closeAsked} data-testid="outcome-close">Cancel</button>
			{/if}
		</div>
	</div>
</section>

<style>
	/* The panel fits the window it stands in (1366 x 768 with its Save in view): a heading, a middle
	   that scrolls only if it must, and a foot with Save and next that never leaves. */
	.form {
		container: outcome / inline-size;
		display: flex;
		flex-direction: column;
		min-width: 0;
		max-height: var(--outcome-max, none);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	/* In the phone's sheet: no card inside the card (review p04). */
	.form.bare {
		border: 0;
		background: transparent;
	}
	.form.bare .middle,
	.form.bare .top,
	.form.bare .foot {
		padding-inline: 0;
	}
	/* The whole sheet scrolls (UI audit, 23 Dec: the middle was a tiny scroll area under the hint,
	   Save and Close); Save stays at the sheet's foot, as a dialog's buttons do. */
	.form.bare {
		max-height: none;
	}
	.form.bare .middle {
		overflow: visible;
	}
	.form.bare .foot {
		position: sticky;
		bottom: calc(-1 * (var(--space-4) + env(safe-area-inset-bottom)));
		z-index: 1;
		padding-bottom: calc(var(--space-4) + env(safe-area-inset-bottom));
		border-radius: 0;
	}
	/* More below the foot (the sheet sets \`data-more-below\` while it is scrolled short of its end):
	   the dialogs' line and fade, so a sentence the foot cuts reads as more, not as missing (UI
	   round 2, no. 6: the brochure reason was sliced under it). */
	:global(.ui-dialog[data-more-below]) .form.bare .foot {
		box-shadow: inset 0 1px 0 var(--control-line);
	}
	:global(.ui-dialog[data-more-below]) .form.bare .foot::before {
		content: '';
		position: absolute;
		inset: auto 0 100% 0;
		height: var(--space-6);
		background: linear-gradient(to bottom, transparent, var(--surface-1));
		pointer-events: none;
	}
	/* 400% zoom or a phone on its side: a stuck foot would leave a thin strip (UX round 2, no. 5;
	   as ActionBar and SaveBar). */
	@media (max-height: 479px) {
		.form.bare .foot {
			position: static;
		}
	}
	.top {
		flex: none;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4) 0;
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	h2:focus {
		outline: none;
	}
	.middle {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		display: grid;
		align-content: start;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.foot {
		flex: none;
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border-top: 1px solid var(--border);
		background: var(--surface-1);
		border-radius: 0 0 var(--radius-card) var(--radius-card);
	}
	.unbooked {
		display: grid;
		gap: var(--space-2);
	}
	.unbooked p {
		margin: 0;
		color: var(--text-strong);
		font-weight: 600;
	}
	.line,
	.ask {
		margin: 0;
		color: var(--text-2);
	}
	.consequence {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.toggle,
	.chips,
	.actions,
	.extras {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	/* Six statuses as 3 x 2 (two columns on a phone). A name is never cut: a long one wraps. */
	.statuses {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-2);
	}
	.status {
		justify-content: flex-start;
		gap: var(--space-2);
		min-width: 0;
		height: auto;
		min-height: var(--hit);
		padding-block: var(--space-1);
		text-align: start;
		line-height: 1.2;
	}
	/* A long name wraps inside its button, never cut (review 8.7: "Future pros…" on a phone). */
	.status .name {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.status kbd.num {
		flex: none;
		display: inline-grid;
		place-items: center;
		width: 20px;
		min-width: 20px;
		height: 20px;
		padding: 0;
		font: var(--t-label);
		line-height: 1;
		color: var(--text-strong);
		border-radius: var(--radius-round);
	}
	.dialled {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.top h2 {
		margin-right: auto;
	}
	.dialled .number {
		font: var(--t-strong);
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
		user-select: all;
	}
	.more {
		min-width: 0;
	}
	/* The keys are shown on a screen with a keyboard; a touch screen has no use for them. */
	kbd {
		font: var(--t-tiny);
		line-height: 16px;
		color: var(--text-2);
		padding: 0 var(--space-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-input, 4px);
		background: var(--surface-2);
	}
	.status kbd.num {
		display: inline-grid;
	}
	/* The chosen status is filled light: its key in the dark (never an empty circle). */
	.status[aria-pressed='true'] kbd.num {
		color: var(--bg);
	}
	/* At the top of Activity (16 Dec, design D) the card is narrow: two columns, the key at the
	   right of each status. */
	@container outcome (max-width: 600px) {
		.statuses {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 5px;
		}
		.status {
			/* The compact height of the card's other choices (round 5, 8.6). */
			min-height: var(--hit-s);
			/* Tight enough that "Meeting scheduled" stays on one line at 1366 (round 3, ui #5). */
			gap: var(--space-1);
			padding-inline: 6px;
			font: var(--t-label);
			font-weight: 600;
		}
		.status kbd.num {
			order: 2;
			margin-left: auto;
		}
	}
	/* Keys on wide screens only (29 Dec), none on a touch screen; the tooltips keep them. */
	@media (hover: none), (max-width: 1439.98px) {
		kbd.hint,
		.save kbd,
		.status kbd.num {
			display: none;
		}
	}
	/* The status's day, time and meeting fields sit in the form itself, never a box in the box
	   (UI round 2, no. 7). */
	.detail {
		display: grid;
		gap: var(--space-3);
	}
	.row {
		display: grid;
		gap: var(--space-2);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.time {
		min-width: 9rem;
	}
	.when {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.when .day {
		width: 11rem;
		max-width: 100%;
	}
	.folded {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
	}
	.change {
		min-height: 24px;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: inherit;
		font-weight: 600;
		text-decoration: underline;
		text-underline-offset: 3px;
		cursor: pointer;
	}
	/* A small laptop: the note is one line until used, and a short window packs the card closer. */
	@media (min-width: 768px) and (max-width: 1399.98px) {
		.remark:not(.opened) textarea {
			height: var(--hit);
		}
	}
	@media (min-width: 768px) and (max-height: 800px) {
		.middle {
			gap: var(--space-2);
			padding-block: var(--space-2);
		}
		.foot {
			padding-block: var(--space-2);
		}
	}
	/* The kit's date width (`Field width="date"`). */
	.date {
		width: 200px;
		max-width: 100%;
	}
	.why {
		align-self: center;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* The reason is a link for whoever can add the PDF: it reads as one (UI round 2, no. 6). */
	a.why {
		color: var(--text-strong);
		text-decoration: underline;
		text-decoration-thickness: 1px;
		text-underline-offset: 3px;
	}
	.booked {
		align-self: center;
		color: var(--text-strong);
	}
	.remark {
		display: grid;
		gap: var(--space-1);
		font: var(--t-label);
	}
	.remark textarea {
		width: 100%;
		resize: none;
	}
	/* As the lead's note box: a dashed warning edge round text that is not saved. */
	.remark textarea.draft {
		border: 1px dashed var(--warning);
	}
	.unsaved {
		font: var(--t-label);
		color: var(--warning);
	}
	.save {
		flex: 1 1 auto;
	}
	.others {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	/* The desktop card: the three other ways on stay on one row under Save (round 4, ui #10: they
	   wrapped onto two more rows). */
	.others .btn {
		padding-inline: var(--space-2);
	}
	/* The client's email is a field like Note and Remarks (round 3, ui #26): the same label. */
	.form :global(.email-needed label) {
		color: inherit;
	}
	/* A phone's sheet: one status a row, full width, never cut (design D). */
	@media (max-width: 767px) {
		.statuses {
			grid-template-columns: minmax(0, 1fr);
		}
		/* Full width with room inside: the narrow card's tight padding is not a phone's (round 5,
		   8.4: the text sat 6 px from the border, and the tick touched the name). */
		.status {
			min-height: var(--hit);
			gap: var(--space-2);
			padding-inline: var(--space-3);
			font: var(--t-body);
		}
		.actions > .btn {
			flex: 1 1 100%;
		}
		/* The three other ways on share one row, each as wide as its words and the last taking the
		   rest (round 5, 8.5: "Call back on…" broke onto three lines in a third). */
		.others {
			flex: 1 1 100%;
			display: grid;
			grid-template-columns: auto auto minmax(0, 1fr);
		}
		/* "Call back…" on a phone: with its tick, "Call back on…" still took two lines. */
		.others .on {
			display: none;
		}
		.others .btn {
			height: auto;
			min-height: var(--hit);
			white-space: normal;
			line-height: 1.2;
		}
	}
</style>
