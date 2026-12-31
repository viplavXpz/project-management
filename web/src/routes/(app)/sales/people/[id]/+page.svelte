<script lang="ts">
	// The lead page, design D "Call brief" (16 Dec 2026, the owner's decisions). One header line:
	// the name and status, role · company · city, the main number with its menu, Call (the page's
	// one orange button), Log outcome and "…". Under it, the call brief on the left (On this call,
	// the person, the company; nothing folded away) and Activity on the right (one box, one list,
	// filters). After a call the outcome card takes the top of Activity, so the brief stays in view.
	//
	// Opened from Today (`?queue=today`), Today's queue is a bar across the top ("Lead 3 of 14",
	// Next, Skip, the whole list on demand) and the menu keeps its words. On a phone the brief and
	// Activity are two tabs, the lead's own bar (Call · Log outcome · …) takes the place of the
	// app's bottom menu, and the outcome is a sheet. The call (the dock, the card) lives in the app
	// layout, so moving from lead to lead never cuts it.
	import { onMount, tick, untrack } from 'svelte';
	import { goto, invalidate, replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { onLive } from '$lib/live/connection.svelte';
	import BackLink from '$lib/ui/BackLink.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { PHONE } from '$lib/ui/icons';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import { sendJson } from '$lib/api/client';
	import { clearToasts, toast } from '$lib/ui/toast.svelte';
	import { flagKeyboard } from '$lib/ui/keyboard';
	import type { MenuEntry } from '$lib/ui/types';
	import { WRAP_UP_FIRST, callItem, fromMyPhone, offlineChoice } from '$lib/sales/calls/menu';
	import { phone } from '$lib/sales/calls/phone.svelte';
	import PhoneOffline from '$lib/sales/calls/PhoneOffline.svelte';
	import { callBeside, callHead } from '$lib/sales/calls/space';
	import { CALL_KEY_TEXT, KEYS_LINE, callKey } from '$lib/sales/calls/keys';
	import { inQueue, queueHref } from '$lib/sales/day/calling-queue';
	import { QueueFeed } from '$lib/sales/day/queue-feed.svelte';
	import QueueBar from '$lib/sales/day/QueueBar.svelte';
	import { shouldAutoCall, triesLine } from '$lib/sales/day/today';
	import BookMeeting from '$lib/sales/google/BookMeeting.svelte';
	import { requestTemplate } from '$lib/sales/google/compose-request.svelte';
	import { canBook, meetingPreset as presetOf } from '$lib/sales/google/book-meeting';
	import { notBooked } from '$lib/sales/people/meeting-guards';
	import { emailBrochure as brochureState } from '$lib/sales/google/brochure';
	import MoveDialog from '$lib/sales/people/MoveDialog.svelte';
	import MarketDialog from '$lib/sales/people/MarketDialog.svelte';
	import { dialText, inBrowserCountries, marketLabel, marketOfPhone } from '$lib/sales/market';
	import { askCallingHours, noteRead, type HoursTarget } from '$lib/sales/calls/calling-hours.svelte';
	import ApolloFetchButton from '$lib/sales/imports/ApolloFetchButton.svelte';
	import { canAssign, ownerText } from '$lib/sales/people/assign';
	import { sdrText } from '$lib/sales/followups';
	import { callTone, lastNote, marketTag, nextStep, placeText, replyBanner, summaryNext } from '$lib/sales/people/lead';
	import { REPLY_DONE_LABEL, replyDoneBody } from '$lib/sales/people/reply-done';
	import Activity from '$lib/sales/people/Activity.svelte';
	import type { ComposeMode } from '$lib/sales/people/activity';
	import LeadBrief from '$lib/sales/people/LeadBrief.svelte';
	import OutcomeForm from '$lib/sales/people/OutcomeForm.svelte';
	import PersonForm from '$lib/sales/people/PersonForm.svelte';
	import { addedText, type ApolloRates } from '$lib/sales/people/add-lead';
	import PersonHeader from '$lib/sales/people/PersonHeader.svelte';
	import SetNextAction from '$lib/sales/people/SetNextAction.svelte';
	import type { BeforeNext } from '$lib/sales/people/next-action-line';
	import { dueAction, nextActionText, speaksForItself } from '$lib/sales/people/next-action';
	import { currentZone, dayAt } from '$lib/format';
	import type { TimelineItem } from '$lib/sales/people/types';
	import { repZone } from '$lib/sales/rep-zone';
	import { whatsappItem } from '$lib/sales/whatsapp/menu';
	import { contactRules } from '$lib/sales/people/brief';
	import { wrapUp } from '$lib/sales/wrapup.svelte';
	import SheetHangUp from '$lib/sales/calls/SheetHangUp.svelte';
	import { leadBar } from '$lib/shell/lead-bar.svelte';

	let { data } = $props();
	const mutator = provideMutator();

	const person = $derived(data.person);
	// Keyed on the id, not the object: a live hint reloads the same person, and that must not close
	// an outcome being written by hand (or what the page asked) on it.
	const personId = $derived(person.id);

	// The status by its name, never its code alone.
	const label = $derived(person.status_label ?? '');

	// What a live hint about this person refetches is the page's own key (`depends` in the load).
	$effect(() => onLive(['sales_person'], () => void invalidate(`app:sales_person:${person.id}`)));
	const reload = () => void invalidate(`app:sales_person:${person.id}`);

	// A reply waiting for an answer (audit 23 Dec): said at the top, with Done to clear it once
	// answered some other way (the Inbox's Done, up to the newest reply shown).
	// Done clears only the reply the banner names (round 2, 24 Dec: it also cleared the missed
	// call), offers Undo, and puts the focus on the lead's name, as the button goes.
	const reply = $derived(replyBanner(person, Date.now()));
	async function replyDone() {
		const body = replyDoneBody(person);
		if (mutator.busy || !body) return;
		const r = await mutator.run<{ undo_token: string | null }>(() => sendJson(fetch, 'POST', `/api/sales/inbox/${person.id}/done`, body), { invalidate: false });
		if (r.status === 'error') toast(r.message, 'error');
		if (r.status !== 'ok') return;
		const token = r.data?.undo_token ?? null;
		toast(token ? 'Reply marked done' : 'A newer reply came in, so it stays.', token ? { undo: () => void undoReplyDone(token) } : 'warning');
		reload();
		void invalidate('app:sales_inbox');
		void tick().then(() => document.querySelector<HTMLElement>('.lead h1')?.focus());
	}
	// Never skipped because another save runs (as the toast's own Undo).
	async function undoReplyDone(token: string) {
		const res = await sendJson(fetch, 'POST', '/api/sales/inbox/undo', { undo_token: token }).catch(() => null);
		if (res?.ok) toast('Undone');
		else toast('It is too late to undo that.', 'warning');
		reload();
		void invalidate('app:sales_inbox');
	}

	// The next lead opens with a clean page: the last one's toasts are not about this one.
	let shownId = untrack(() => person.id);
	$effect(() => {
		if (person.id !== shownId) {
			shownId = person.id;
			clearToasts();
		}
	});

	// The lead sees who has the person and moves them by hand (design §9.2).
	const canSeeAll = $derived((data.me.sales_caps ?? []).includes('sales.see_all'));
	const canMove = $derived(canAssign(data.me));
	let moving = $state(false);
	let changingMarket = $state(false);
	let bookOpen = $state(false);
	let booked = $state(0);
	let editOpen = $state(false);
	let editAt = $state<'contact' | 'company' | null>(null);
	// Typed details or a contact switch not saved yet: Escape, Back and Cancel ask first (round 2).
	let editDirty = $state(false);
	let keysOpen = $state(false);
	let addingLead = $state(false);
	// "Find number and email" (Apollo) for this one lead (17 Dec): the sales lead and Admins, who
	// may spend credits (`sales.import`); the cost is shown before anything is spent.
	const canFind = $derived((data.me.sales_caps ?? []).includes('sales.import'));
	let finder: ReturnType<typeof ApolloFetchButton> | undefined = $state();
	// Greyed while Apollo is not set up (owner, 22 Dec), so nobody presses it only to be told no.
	// Unknown (still asking, or the ask failed): offered, and the server's refusal says why.
	let apolloSetUp = $state<boolean | null>(null);
	$effect(() => {
		if (!canFind || apolloSetUp !== null) return;
		fetch('/api/sales/apollo/rates')
			.then((r) => (r.ok ? (r.json() as Promise<ApolloRates>) : null))
			.then((r) => {
				if (r) apolloSetUp = r.set_up;
			})
			.catch(() => {});
	});

	// ---- Phone or laptop: the phone's tabs and bar.
	let narrow = $state(false);
	let phoneTab = $state<'brief' | 'activity'>('brief');
	onMount(() => {
		const q = window.matchMedia('(max-width: 767px)');
		const set = () => (narrow = q.matches);
		set();
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});
	// The lead's bar takes the place of the app's bottom menu while the lead is open (phone).
	$effect(() => {
		leadBar.open = narrow;
		return () => {
			leadBar.open = false;
		};
	});
	let keyboard = $state(false);
	$effect(() => (narrow ? flagKeyboard((up) => (keyboard = up)) : undefined));

	// ---- The Activity box: Note, WhatsApp or Email. ?tab= opens WhatsApp or Email straight away
	// (the number's WhatsApp sends ?tab=whatsapp&compose=1, a due Email ?tab=email&compose=followup).
	const due = $derived(dueAction(person, repZone.today()));
	const writes = $derived(due === 'email' || due === 'whatsapp');
	let mode = $state<ComposeMode>('note');
	let threadId = $state<string | null>(null);
	let filterCalls = $state(false);
	const focusBox = $derived(page.url.searchParams.get('compose') === '1');
	const followUp = $derived(page.url.searchParams.get('compose') === 'followup');
	const tabParam = $derived(page.url.searchParams.get('tab'));
	$effect(() => {
		void personId;
		const t = tabParam;
		untrack(() => {
			threadId = null;
			if (t === 'whatsapp' || t === 'email') {
				mode = t;
				phoneTab = 'activity';
			} else if (due === 'whatsapp' || due === 'email') mode = due;
			else mode = 'note';
			filterCalls = t === 'calls';
		});
	});

	/** WhatsApp in the Activity box, in place (no reload), with its box ready: the number's
	 *  WhatsApp and the outcome form's "WhatsApp instead" (CRM feedback, 14 Dec). */
	async function openWhatsApp() {
		const url = new URL(page.url.href);
		url.searchParams.set('tab', 'whatsapp');
		url.searchParams.set('compose', '1');
		await goto(url.pathname + url.search, { shallow: true, replace: true });
		mode = 'whatsapp';
		phoneTab = 'activity';
		document.querySelector<HTMLElement>('[data-testid="activity-composer"]')?.scrollIntoView({ block: 'center', behavior: 'smooth' });
	}

	/** "Email the brochure" (17 Dec: the brochure is the "Brochure" email template with its PDF):
	 *  the Email box, in place, starting from that template. */
	function emailBrochure() {
		const id = person.brochure_template_id;
		if (!id) return;
		// No address (or no email allowed): the Email box says why, and nothing waits to fill it
		// later. Google not connected: the request lapses after a few seconds (review, 17 Dec).
		if (!emailOff) requestTemplate(person.id, id);
		mode = 'email';
		phoneTab = 'activity';
		void tick().then(() =>
			document.querySelector<HTMLElement>('[data-testid="activity-composer"]')?.scrollIntoView({ block: 'center', behavior: 'smooth' })
		);
	}

	/** Book meeting from the menu starts from the lead's meeting day and time when a meeting
	 *  status already set them (17 Dec: asked once). */
	// Never from a meeting already booked: that one is moved from the meeting line (review,
	// 17 Dec), and the menu does not offer Book meeting then.
	const meetingPreset = $derived(presetOf(person, repZone.zone));
	// "Email the brochure" only once the Brochure template has its PDF (review, 17 Dec).
	const brochure = $derived(brochureState(person, (data.me.sales_caps ?? []).includes('sales.settings')));

	// ---- Call ----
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
	const call = $derived(phoneRef ? callItem(personRef, phoneRef) : null);
	const wa = $derived(phoneRef ? whatsappItem(personRef, phoneRef) : null);

	// The browser phone is offline: Call says so, with Reconnect and Call from my phone (spec
	// Part 4), instead of doing nothing. Gone once the phone is back.
	const offline = $derived(phoneRef ? offlineChoice(personRef, phoneRef) : false);
	let offlineAsked = $state(false);
	$effect(() => {
		if (!offline) offlineAsked = false;
	});
	$effect(() => {
		void personId;
		untrack(() => (offlineAsked = false));
	});
	// "Call with your phone" (22 Dec): a number outside India that the browser cannot call (no
	// international calling yet, or calling not set up).
	const OWN_PHONE = 'Call with your phone';
	const ownPhone = $derived.by(() => {
		const s = phone.state;
		if (!s.configKnown || !mainPhone?.valid || person.do_not_contact) return null;
		const e164 = mainPhone.e164;
		if (marketOfPhone(e164) === 'india' || (s.calling && inBrowserCountries(e164, s.countries))) return null;
		return e164;
	});

	// A greyed Call says why under the header (A11Y-5), never in a title only.
	const callReason = $derived(!call ? 'No number to call' : call.disabled && !offline ? call.reason : undefined);
	/** "Call", or what Call does instead ("Call from my phone"; "Call with your phone" for a
	 *  number the browser cannot call, one name with the panel under the header). */
	const callWords = $derived(call && call.label !== 'Call' ? (ownPhone ? OWN_PHONE : call.label) : 'Call');
	// The header's button says just "Call", so the header stays one row on a small laptop; "Call from
	// my phone" is its name and tooltip (29 Dec). A number outside India keeps its own words.
	const callShown = $derived(callWords === 'Call from my phone' ? 'Call' : callWords);
	// The lead's hours for the calling-hours question: the server's zone and calls_from, read with
	// the lead (noted when, so a page left open is read again before a call).
	const hoursTarget = $derived<HoursTarget>({ id: person.id, name: person.name, zone: person.zone, calls_from: person.calls_from });
	$effect(() => {
		void person;
		untrack(() => noteRead(person.id, { zone: person.zone, calls_from: person.calls_from }));
	});
	/** Ask first outside 9:00 to 19:00 where the lead is; true when the call may go ahead, and
	 *  the same lead is still open. */
	async function mayCall(): Promise<boolean> {
		const id = person.id;
		const ok = await askCallingHours(hoursTarget);
		return ok && person.id === id;
	}
	// Call, Alt+C, the bar's Call and "Call with your phone" (review, 23 Dec: every way asks).
	async function pressCall() {
		cancelAutoCall();
		if (call && (offline || !call.disabled) && !(await mayCall())) return;
		if (offline) offlineAsked = true;
		else call?.run();
	}

	// Why WhatsApp or Email cannot be written in the Activity box (greyed there with the reason).
	const rules = $derived(contactRules(person));
	const waOff = $derived(
		!rules[1].ok ? rules[1].why : !phoneRef ? 'no number' : wa === null ? 'not set up' : wa.disabled ? (wa.reason ?? 'not possible').replace(/\.$/, '').toLowerCase() : ''
	);
	const emailOff = $derived(rules[2].ok ? '' : rules[2].why);

	// Alt+C calls, Alt+O logs an outcome (Alt+H hangs up: the call card listens, on any page).
	// Always with Alt, never a bare letter, so a note or a remark is never read as a command.
	function onkey(e: KeyboardEvent) {
		const k = callKey(e);
		if (k === 'call') {
			e.preventDefault();
			if (call) void pressCall();
		} else if (k === 'outcome') {
			e.preventDefault();
			openOutcome();
		}
	}
	/** Open the outcome form, or bring the focus back to it when it is open. */
	function openOutcome() {
		if (formOpen) document.getElementById('outcome-h')?.focus();
		else manual = true;
	}

	// "Call" on a row of Today (or "Start calling") opens this page with ?call=1: dial once the
	// phone knows how (in the browser, or from the rep's own phone). Anything the rep does by hand
	// first (Call, Call from my phone) takes its place: the page never dials the lead again.
	// Outside the lead's calling hours it asks first, as Call does; "Not now" leaves the lead open
	// and calls nobody.
	let autoCalledFor: string | null = null;
	function cancelAutoCall() {
		autoCalledFor = personId;
		if (!shouldAutoCall(page.url.searchParams)) return;
		const url = new URL(page.url.href);
		url.searchParams.delete('call');
		replaceState(url.pathname + url.search, page.state);
	}
	// A due Email or WhatsApp next action: the page never dials by itself (CRM feedback, 14 Dec).
	$effect(() => {
		if (autoCalledFor === personId || !shouldAutoCall(page.url.searchParams)) return;
		if (writes) return;
		const s = phone.state;
		const ready = s.configKnown && (!s.calling || s.narrow || s.dock !== 'offline');
		// From Today the queue is read first: once called, a lead leaves Today's sections, and a
		// first read after the call would list it last, under "Done today".
		if (!ready || !call || (queued && !feed.ready && !feed.failed)) return;
		cancelAutoCall();
		if (call.disabled) return;
		const dial = call;
		void mayCall().then((ok) => {
			if (ok) dial.run();
		});
	});

	// ---- The outcome form ----
	const pending = $derived(wrapUp.pending);
	const pendingHere = $derived(pending && pending.personId === person.id ? pending : null);
	let manual = $state(false);
	let formDirty = $state(false);
	// "Change" on your latest outcome in Activity (CRM feedback, 14 Dec).
	let changing = $state<TimelineItem | null>(null);
	// It opens with the entry's own outcome, note and follow-up (review 8.6).
	const text = (v: unknown) => (typeof v === 'string' && v !== '' ? v : null);
	const editing = $derived(
		changing
			? {
					entryId: changing.id,
					kind: changing.kind === 'call' ? ('call' as const) : ('status' as const),
					connected: changing.data?.connected === true,
					status: text(changing.data?.to),
					remark: text(changing.data?.remark),
					followUpOn: text(changing.data?.follow_up_on),
					followUpTime: text(changing.data?.follow_up_time),
					reason: text(changing.data?.lost_reason),
					// The lead as it was before this outcome: saving starts from there.
					at: changing.at,
					before: (changing.data?.before_next ?? null) as BeforeNext | null
				}
			: null
	);
	const formOpen = $derived(pendingHere !== null || manual || changing !== null);
	$effect(() => {
		void personId;
		manual = false;
		changing = null;
	});
	function closeForm() {
		manual = false;
		changing = null;
	}
	// The form goes (closed, "Didn't call", saved) and takes the focused control with it: the
	// focus goes to Log outcome, where the next one starts, never to <body> (sales crawl, 22 Dec).
	// Not when it moved on by itself (Save and next opens the next lead; a phone sheet's Dialog
	// gives it back to its own opener).
	let formWasOpen = false;
	$effect(() => {
		const open = formOpen;
		if (formWasOpen && !open) {
			void tick().then(() => {
				const at = document.activeElement;
				if (at && at !== document.body) return;
				document.querySelector<HTMLElement>('[data-testid="log-outcome"]')?.focus();
			});
		}
		formWasOpen = open;
	});
	// The one-column layout (`.cols` under the container query, the lead under 900 px: a window
	// narrower than about 960 px). There the outcome card stands above the brief while it is open, so its
	// choices and Save are on the first screen (round 7, 6.1: it opened under the brief, below the
	// fold); beside the brief it stays at the top of Activity.
	let leadWidth = $state(0);
	const above = $derived(formOpen && !narrow && leadWidth > 0 && leadWidth < 900);
	// Opened with the page scrolled away from it: brought into view, its top first.
	$effect(() => {
		if (!above) return;
		void tick().then(() => {
			const card = document.querySelector<HTMLElement>('[data-testid="lead-page"] .outcome');
			if (!card) return;
			const r = card.getBoundingClientRect();
			const clear = parseFloat(getComputedStyle(card).scrollMarginTop) || 0;
			if (r.top < clear - 1 || r.bottom > window.innerHeight + 1) card.scrollIntoView({ block: 'start' });
		});
	});

	// The app's "call not logged yet" banner keeps quiet here while this page says it itself ("Wrap up
	// the last call first · Open Vikram") or the outcome card is open (round 7, 6.2: it said the same
	// thing twice, over the card's foot).
	$effect(() => {
		if (callReason !== WRAP_UP_FIRST && !(formOpen && !narrow)) return;
		const root = document.documentElement;
		root.setAttribute('data-wrapup-quiet', '');
		return () => root.removeAttribute('data-wrapup-quiet');
	});

	/** The outcome card fits the window from where it stands at rest (1366 x 768 with Save in view):
	 *  its middle scrolls if it must. Its size never follows the page's scroll (23 Dec): sized from
	 *  its own on-screen top, a resize changed the page's height, the browser clamped the scroll,
	 *  the sticky card's top moved and it resized again, so Save moved under a click. Now the top it
	 *  is sized from is where its column starts in the page (the card comes first in it), which the
	 *  card's own size, and the scroll, never change; or, where the card cannot fit from there (a
	 *  narrow window puts it under the brief), the sticky top it holds at once scrolled to. The
	 *  window's height and what stands at its foot (`--page-bottom`) are the CSS's (`.outcome`). */
	function fitToWindow(node: HTMLElement) {
		let last = '';
		const fit = () => {
			const column = node.parentElement;
			if (!column) return;
			const c = getComputedStyle(column);
			const rest = column.getBoundingClientRect().top + window.scrollY + (parseFloat(c.paddingTop) || 0) + (parseFloat(c.borderTopWidth) || 0);
			const pinned = parseFloat(getComputedStyle(node).top) || 0;
			const foot = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--page-bottom')) || 0;
			const top = window.innerHeight - rest - 16 - foot >= 320 ? rest : pinned;
			const value = `${Math.max(0, Math.round(top))}px`;
			if (value === last) return;
			last = value;
			node.style.setProperty('--outcome-top', value);
		};
		fit();
		// What is above the card can change (the call card's slot in the header, a reason line, the
		// brief above it on a narrow window): the page area changes size then. Never on scroll.
		const sizes = new ResizeObserver(fit);
		sizes.observe(document.getElementById('main') ?? document.body);
		addEventListener('resize', fit);
		return {
			destroy() {
				sizes.disconnect();
				removeEventListener('resize', fit);
			}
		};
	}

	// ---- From Today: the queue bar ----
	const queued = $derived(inQueue(page.url.searchParams));
	const feed = new QueueFeed();
	$effect(() => {
		if (!queued) return;
		return untrack(() => feed.start({ preview: !!data.me.preview_of }));
	});
	/** Save and next from Today: the queue's next lead, from Today. */
	async function queueNext(id: string): Promise<string | null> {
		const n = await feed.nextAfter(id);
		return n ? queueHref(n.id) : null;
	}

	// ---- The brief's "On this call" ----
	// "0 of 5" too: the brief always says how many tries are left (triesLine is empty at 0).
	const tries = $derived(triesLine(person.tries, person.tries_max) || (person.tries_max ? `0 of ${person.tries_max}` : '0'));
	const note = $derived(lastNote(person.last_note));
	const noteMeta = $derived(
		person.last_note && typeof person.last_note === 'object' && person.last_note.at
			? [dayAt(person.last_note.at, currentZone()), person.last_note.by ?? ''].filter(Boolean).join(' · ')
			: ''
	);
	const next = $derived(
		nextStep(
			{
				statusName: label,
				status: person.status,
				lane: person.lane,
				follow_up_on: person.follow_up_on,
				follow_up_time: person.follow_up_time,
				meeting_at: person.meeting_at,
				tries: person.tries,
				tries_max: person.tries_max
			},
			{ today: repZone.today(), zone: repZone.zone }
		)
	);
	/** What the next step says, once: never the status the chip beside the name already says. An
	 *  Email or WhatsApp action, or one waiting for something, says itself (CRM feedback, 14 Dec). */
	const nextText = $derived(speaksForItself(person) ? nextActionText(person) : summaryNext(next, label));
	const dueMark = $derived(
		person.lane === 'closed' || !person.follow_up_on ? null : person.follow_up_on < repZone.today() ? ('late' as const) : person.follow_up_on === repZone.today() ? ('due' as const) : null
	);
	// "Set next action": not on a closed or parked lead.
	const canSetNext = $derived(person.lane !== 'closed' && !person.parked);
	let settingNext = $state(false);
	let nextTitle = $state('Set next action');
	async function setNext(title = 'Set next action') {
		nextTitle = title;
		// After a send that did the action, read the lead first: the dialog starts from what is
		// left, never from the action just done (review finding 7).
		if (title !== 'Set next action') await invalidate(`app:sales_person:${person.id}`);
		settingNext = true;
	}

	// The header's meta line: role · company · place, and for the sales lead the rep (and SDR). The
	// place is the lead's own location ("Lahore, Pakistan"); the market is its own label beside the
	// name, never joined to the place ("Lahore · India" read as if Lahore were in India, 23 Dec).
	const place = $derived(placeText(person.location));
	const market = $derived(marketTag(person.market, data.me.sales_markets));
	// A person's name at the end of a part is never broken across lines (round 7, 6.10: "Handed over
	// by Ravi" / "Rep" on a phone); `name` is that end.
	const metaTail = $derived.by(() => {
		const sdr = sdrText(person);
		const by = person.sdr_name ?? '';
		return [
			{ text: place, name: '' },
			canSeeAll ? { text: 'SDR: ', name: ownerText(person) } : { text: '', name: '' },
			sdr && by && sdr.endsWith(by) ? { text: sdr.slice(0, sdr.length - by.length), name: by } : { text: sdr, name: '' }
		].filter((m) => m.text || m.name);
	});

	function edit(at?: 'contact' | 'company') {
		editAt = at ?? null;
		editOpen = true;
	}

	const menu = $derived<MenuEntry[]>([
		...(canBook(person) ? [{ label: 'Book meeting', onselect: () => (bookOpen = true) }] : []),
		// The brochure is the "Brochure" email template with its PDF (17 Dec).
		brochure.ready ? { label: 'Email the brochure', onselect: emailBrochure } : { label: 'Email the brochure (no PDF yet)', disabled: true },
		...(canMove
			? [
					{ label: 'Move to…', onselect: () => (moving = true) },
					{ label: 'Change market…', onselect: () => (changingMarket = true) }
				]
			: []),
		...(canFind
			? [
					apolloSetUp === false
						? { label: 'Find number and email (Apollo not set up)', disabled: true }
						: { label: 'Find number and email', onselect: () => void finder?.ask() }
				]
			: []),
		{ label: 'Edit details', onselect: () => edit() },
		...(person.company_id ? [{ label: `Add lead at ${person.company_name ?? 'this company'}`, onselect: () => (addingLead = true) }] : []),
		...(narrow ? [] : [{ label: 'Keyboard keys', onselect: () => (keysOpen = true) }])
	]);
</script>

<svelte:head><title>{person.name} · Sales</title></svelte:head>

{#snippet offlineAsk()}
	<PhoneOffline
		onreconnect={pending || formOpen ? null : phone.state.reconnect}
		reconnecting={phone.state.reconnecting}
		timedOut={phone.state.timedOut}
		held={phone.state.reconnect && (pending || formOpen) ? 'Reconnect after the outcome is saved.' : ''}
		onmyphone={() => {
			cancelAutoCall();
			offlineAsked = false;
			if (phoneRef) fromMyPhone(personRef, phoneRef).run();
		}}
	/>
{/snippet}

<!-- Activity with the card drawn above the brief: nothing at its top, its note box folded as with the card. -->
{#snippet cardAbove()}{/snippet}

{#snippet outcomeCard()}
	<!-- One card for the call (CRM feedback, 14 Dec): the result, the outcome, the next action and
	     the note. R44: a floating call card stands beside it, never over its choices or Save. -->
	<div class="outcome" use:callBeside={true} use:fitToWindow>
		<OutcomeForm {person} {editing} onwhatsapp={openWhatsApp} onemailbrochure={emailBrochure} pending={pendingHere} next={queued ? queueNext : undefined} onsave={queued ? (id) => feed.saving(id) : undefined} onclose={closeForm} />
	</div>
{/snippet}

<svelte:window onkeydown={onkey} />

{#if queued}
	<div class="qwrap">
		<QueueBar rows={feed.rows} current={person.id} waiting={pending?.personId ?? null} ready={feed.ready} failed={feed.failed} phone={narrow} />
	</div>
{:else}
	<div class="crumb"><BackLink parent={{ label: 'Leads', href: '/sales/people' }} /></div>
{/if}

<div class="lead" class:queued bind:clientWidth={leadWidth} data-testid="lead-page">
	<header class="hd">
		<div class="who">
			<div class="title">
				<h1 tabindex="-1" title={person.name}>{person.name}</h1>
				{#if label}<Status kind="neutral" text={label} />{/if}
				{#if market}<span class="mkt" data-testid="lead-market">{market}</span>{/if}
			</div>
			<p class="meta" data-testid="page-meta">
				{#if person.job_title}<span>{person.job_title}</span>{/if}
				{#if person.company_id && person.company_name}
					<a href="/companies/{person.company_id}" data-testid="person-company">{person.company_name}</a>
				{:else if person.company_name}
					<span>{person.company_name}</span>
				{/if}
				{#each metaTail as m (m.text + m.name)}<span data-testid={m.text === place && !m.name ? 'lead-place' : undefined}
						>{m.text}{#if m.name}<span class="nm">{m.name}</span>{/if}</span
					>{/each}
			</p>
		</div>
		<!-- The number and the buttons go together: beside the name while it has room, else on a row
		     of their own under it. -->
		<div class="side">
			{#if !narrow && formOpen}
				<!-- Log outcome's room while the form is open (round 6, 8.6): the row stays as wide as
				     with the button, so the header never jumps a line when the form opens or closes. -->
				<span class="btn quiet keep-room" aria-hidden="true">Log outcome <kbd>{CALL_KEY_TEXT.outcome}</kbd></span>
			{/if}
			<PersonHeader {person} part="main" />
			{#if !narrow}
				<div class="acts">
					<button
						type="button"
						class="btn call"
						class:quiet={callTone(formOpen) === 'quiet' || writes}
						aria-disabled={callReason ? 'true' : undefined}
						aria-describedby={callReason ? `call-reason-${person.id}` : undefined}
						aria-keyshortcuts="Alt+C" aria-label={callShown === callWords ? undefined : callWords} title={callReason ? undefined : `${callWords} (Alt+C)`}
						onclick={pressCall}
						data-testid="call-main"
					>
						<Icon path={PHONE} size={18} />{callShown} <kbd>{CALL_KEY_TEXT.call}</kbd>
					</button>
					{#if !formOpen}
						<button type="button" class="btn quiet" aria-keyshortcuts="Alt+O" title="Log outcome (Alt+O)" onclick={openOutcome} data-testid="log-outcome">
							Log outcome <kbd>{CALL_KEY_TEXT.outcome}</kbd>
						</button>
					{/if}
					<OverflowMenu label="More for {person.name}" items={menu} testid="person-more" />
				</div>
			{/if}
		</div>
		{#if !narrow}
			<!-- The call controls (screen review 07, ruling 2): the call card (state, Mute, Keypad, Hang
			     up) stands in this slot while a call is in hand, a row of its own under the name, the
			     number and Call, so it never covers them (UI audit, 23 Dec). -->
			<div class="call-head" use:callHead></div>
		{/if}
	</header>

	{#if callReason}
		<p class="call-reason" id="call-reason-{person.id}" data-testid="call-reason">
			{callReason}{#if call?.go}{' '}<a class="call-go" href={call.go.href} data-testid="call-go">{call.go.label}</a>{/if}
		</p>
	{/if}
	{#if offlineAsked && offline}
		<div class="offline-place">{@render offlineAsk()}</div>
	{/if}
	{#if person.do_not_contact}<p class="flag" data-testid="dnc">Marked do not contact.</p>{/if}
	{#if reply}
		<div class="replied" role="status" data-testid="reply-banner">
			<p class="replied-text">
				<strong>{reply.text}</strong>{#if reply.preview}<span class="replied-words">“{reply.preview}”</span>{/if}
			</p>
			{#if !person.read_only && !data.me.preview_of}
				<button type="button" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={replyDone} data-testid="reply-done">{REPLY_DONE_LABEL}</button>
			{/if}
		</div>
	{/if}
	{#if person.market && person.market_fit === false}
		<p class="misfit" data-testid="market-misfit">Number or country outside {marketLabel(person.market)}</p>
	{/if}
	{#if notBooked(person, new Date())}
		<div class="unbooked" role="status" data-testid="meeting-unbooked">
			<div>
				<p class="unbooked-head">Meeting time set but not booked in the portal: no invite or reminders go to the client.</p>
				<p class="unbooked-more">If you made the invite in Google yourself, book it here instead and delete yours, so reminders go.</p>
			</div>
			{#if !person.read_only && !data.me.preview_of}
				<button type="button" class="btn quiet" onclick={() => (bookOpen = true)} data-testid="meeting-unbooked-book">Book meeting</button>
			{/if}
		</div>
	{/if}
	{#if ownPhone}
		<section class="own-phone" aria-labelledby="own-phone-h" data-testid="call-with-phone">
			<h2 id="own-phone-h">{OWN_PHONE}</h2>
			<!-- The number to dial, a tap-to-call link on a phone. It is the same action as the
			     header's Call: it asks outside calling hours, then opens the dialler and the wrap-up,
			     so "Wrap up the last call first" holds here too. -->
			<p class="own-number">
				<a
					href="tel:{ownPhone}"
					aria-label="{OWN_PHONE}: {dialText(ownPhone)}"
					aria-disabled={callReason ? 'true' : undefined}
					aria-describedby={callReason ? `call-reason-${person.id}` : undefined}
					onclick={(e) => {
						e.preventDefault();
						void pressCall();
					}}
					data-testid="call-with-phone-link">{dialText(ownPhone)}</a
				>
			</p>
			<p class="own-then">Then log how it went.</p>
			{#if !formOpen}
				<button type="button" class="btn quiet" onclick={openOutcome} data-testid="call-with-phone-log">Log the outcome</button>
			{/if}
		</section>
	{/if}

	{#if narrow}
		<div class="ptabs" role="tablist" aria-label="Lead">
			<button type="button" role="tab" class="ptab" aria-selected={phoneTab === 'brief'} onclick={() => (phoneTab = 'brief')} data-testid="tab-brief">Brief</button>
			<button type="button" role="tab" class="ptab" aria-selected={phoneTab === 'activity'} onclick={() => (phoneTab = 'activity')} data-testid="tab-activity">Activity</button>
		</div>
	{/if}

	<div class="cols">
		{#if above}{@render outcomeCard()}{/if}
		{#if !narrow || phoneTab === 'brief'}
			<LeadBrief
				{person}
				{nextText}
				due={dueMark}
				{tries}
				{note}
				{noteMeta}
				{canSetNext}
				onsetnext={() => setNext()}
				onbook={() => (bookOpen = true)}
				onedit={edit}
				{booked}
				{formOpen}
				layout={narrow ? 'phone' : 'wide'}
			/>
		{/if}
		{#if !narrow || phoneTab === 'activity'}
			<Activity
				{person}
				timeline={data.timeline}
				bind:mode
				bind:threadId
				{focusBox}
				{followUp}
				{waOff}
				{emailOff}
				calls={filterCalls}
				outcome={formOpen && !narrow ? (above ? cardAbove : outcomeCard) : undefined}
				onchanged={reload}
				onchange={(i) => (changing = i)}
				onactiondone={() => setNext('What next?')}
			/>
		{/if}
	</div>
</div>

{#if canMove}
	<MoveDialog bind:open={moving} title="Move {person.name}" personIds={[person.id]} market={person.market ?? null} />
	<MarketDialog bind:open={changingMarket} personId={person.id} name={person.name} market={person.market ?? null} />
{/if}
<!-- No remarks: the lead's meeting remarks are the studio's own notes and never go on the client's
     invitation (round 4, 5.1); the window has its own box for that. -->
<BookMeeting personId={person.id} bind:open={bookOpen} button={false} day={meetingPreset.day} time={meetingPreset.time} onbooked={() => (booked++, reload())} />
<SetNextAction {person} bind:open={settingNext} title={nextTitle} />
{#if canFind}
	<ApolloFetchButton bind:this={finder} target={{ person_ids: [person.id] }} button={false} title="Find number and email" onstarted={reload} />
{/if}
{#if person.company_id}
	<!-- Added from a lead page: the rep is usually mid-call with the colleague, so the page stays
	     and says so, with the new lead a click away (17 Dec). -->
	<PersonForm
		bind:open={addingLead}
		companyId={person.company_id}
		companyName={person.company_name ?? 'this company'}
		onsaved={(id, name) => {
			toast(addedText(name), { link: { label: 'Open', href: `/sales/people/${id}` } });
			reload();
		}}
	/>
{/if}

<!-- The person's details (the Details tab's fields, 16 Dec), saved together by Save (UI audit, 23 Dec). -->
<Dialog
	bind:open={editOpen}
	title="Edit {person.name}"
	size="lg"
	dirty={editOpen && editDirty}
	initialFocus={() =>
		editAt === 'contact'
			? document.querySelector<HTMLElement>('[data-testid="opt-dnc"]')
			: editAt === 'company'
				? document.querySelector<HTMLElement>('[data-testid="edit-company-input"]')
				: null}
>
	<PersonHeader {person} part="fields" companyOpen={editAt === 'company'} bind:dirty={editDirty} onclose={() => (editOpen = false)} />
</Dialog>

<Dialog bind:open={keysOpen} title="Keyboard keys" size="sm">
	<ul class="keys" data-testid="keys-line">
		{#each KEYS_LINE.replace(/^Keys:\s*/, '').split(' · ') as k (k)}<li>{k}</li>{/each}
	</ul>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (keysOpen = false)}>Close</button>
	</div>
</Dialog>

{#if narrow}
	<!-- On a phone the form is a sheet over the page. It cannot be dismissed until saved. -->
	<Dialog
		open={formOpen}
		title="Outcome for {person.name}"
		dismissible={pendingHere === null && !formDirty}
		onOpenChange={(o) => {
			if (!o && !pendingHere) closeForm();
		}}
	>
		<div class="sheet-form">
			<OutcomeForm {person} {editing} onwhatsapp={openWhatsApp} onemailbrochure={emailBrochure} pending={pendingHere} next={queued ? queueNext : undefined} onsave={queued ? (id) => feed.saving(id) : undefined} bind:dirty={formDirty} bare onclose={closeForm} />
		</div>
		<!-- Last, so the sheet's first field keeps the focus on open and Enter never hangs up. -->
		<SheetHangUp />
	</Dialog>

	<!-- The lead's own bar: Call · Log outcome · … in place of the app's bottom menu. -->
	<div class="pspace" aria-hidden="true"></div>
	<div class="pbar" class:hidden={keyboard} role="group" aria-label="Lead actions" data-bottom-bar data-testid="lead-bar">
		<button
			type="button"
			class="btn call"
			class:quiet={callTone(formOpen) === 'quiet' || writes}
			aria-disabled={callReason ? 'true' : undefined}
			aria-describedby={callReason ? `call-reason-${person.id}` : undefined}
			aria-label={callWords}
			onclick={pressCall}
			data-testid="call-main"
		>
			<Icon path={PHONE} size={18} />Call
		</button>
		<button type="button" class="btn quiet" onclick={openOutcome} data-testid="log-outcome">Log outcome</button>
		<OverflowMenu label="More for {person.name}" items={menu} testid="person-more" />
	</div>
{/if}

<style>
	/* The queue bar runs across the page area, edge to edge of the frame. */
	.qwrap {
		margin: calc(-1 * var(--space-5)) calc(-1 * var(--space-6)) var(--space-3);
	}
	.crumb {
		margin: calc(-1 * var(--space-2)) 0 var(--space-1);
		font: var(--t-label);
	}
	.lead {
		container: lead / inline-size;
	}
	/* Header: who, the number, the call. */
	/* The name comes first (UI audit, 23 Dec: "Vikra…", "Ne…"): it keeps room for about 14
	   characters, and the number and the buttons go to a second row before it is cut. */
	.hd {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		padding-bottom: var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.who {
		flex: 1 1 auto;
		min-width: min(16rem, 100%);
	}
	.side {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2) var(--space-4);
		margin-left: auto;
		max-width: 100%;
	}
	.title {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
	}
	/* The status and the market are never cut; only a very long name is, after two lines (round 5,
	   8.9: it was cut on one line with no way to read the rest; the whole name is its title). */
	.title > :global(:not(h1)) {
		flex: none;
	}
	h1 {
		margin: 0;
		min-width: 0;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	h1:focus {
		outline: none;
	}
	/* The lead's market, a small label of its own (never part of the place). */
	.mkt {
		flex: none;
		padding: 0 var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-input, 4px);
		font: var(--t-tiny);
		line-height: 18px;
		color: var(--text-2);
		white-space: nowrap;
	}
	.meta {
		margin: 2px 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	/* A phone wraps the line instead of cutting it (round 3, ui no. 3: "Handed over by Rav…" could
	   not be read whole). */
	@media (max-width: 767px) {
		.meta {
			white-space: normal;
			overflow-wrap: anywhere;
		}
	}
	.meta > :global(* + *)::before {
		content: ' · ';
		color: var(--text-2);
		font-weight: 400;
	}
	.nm {
		white-space: nowrap;
	}
	.meta a {
		font-weight: 600;
		text-decoration: none;
	}
	.meta a:hover {
		text-decoration: underline;
	}
	/* Not seen, not pressed: only its width counts. It stands first, where the room is anyway (left
	   of the number), and gives back the side's wider gap so it takes exactly the button's room. */
	.keep-room {
		visibility: hidden;
		pointer-events: none;
		white-space: nowrap;
		margin-inline-end: calc(var(--space-2) - var(--space-4));
	}
	/* Not while the call card stands in the header: its own row comes with the form then, so the
	   header moves anyway, and at 1280x720 the kept room put the number on a second row and the
	   first outcome choice under the fold (R44). */
	:global(html[data-call-card][data-call-head]) .keep-room {
		display: none;
	}
	.acts {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
	}
	.acts > :global(.btn) {
		white-space: nowrap;
	}
	.acts :global(.btn.icon) {
		border: 1px solid var(--control-line);
	}
	.call {
		gap: var(--space-2);
	}
	/* The greyed Call: readable (A11Y-5), outlined like a quiet button, its reason under the header. */
	.call[aria-disabled='true'] {
		opacity: 1;
		background: transparent;
		color: var(--text-2);
		border-color: var(--control-line);
	}
	/* The call card stands here while a call is in hand (callHead; wide screens only): the slot
	   keeps its room. */
	.call-head {
		display: none;
	}
	@media (min-width: 768px) {
		:global(html[data-call-card][data-call-head]) .call-head {
			display: block;
			flex: 1 1 100%;
			height: var(--call-card-h, 0px);
		}
	}
	kbd {
		margin-inline-start: var(--space-1);
		font: var(--t-tiny);
		line-height: 16px;
		padding: 0 var(--space-1);
		border: 1px solid currentColor;
		border-radius: var(--radius-input, 4px);
	}
	/* The keys are drawn on wide screens only; each button's tooltip keeps them (29 Dec). */
	@media (hover: none), (max-width: 1439.98px) {
		kbd {
			display: none;
		}
	}
	.call-reason {
		margin: var(--space-2) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.call-go {
		color: var(--text-strong);
	}
	.offline-place {
		display: flow-root;
		margin-top: var(--space-2);
	}
	.flag {
		margin: var(--space-2) 0 0;
		color: var(--danger);
		font: var(--t-strong);
	}
	.misfit {
		margin: var(--space-2) 0 0;
		color: var(--warning);
		font: var(--t-strong);
	}
	.unbooked {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-3);
	}
	.unbooked p {
		margin: 0;
	}
	.unbooked-head {
		color: var(--warning);
		font: var(--t-strong);
	}
	.unbooked-more {
		color: var(--text-2);
		font: var(--t-label);
	}
	.replied {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-3);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.replied-text {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
		margin: 0;
		min-width: 0;
		color: var(--text-strong);
	}
	.replied-words {
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.own-phone {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.own-phone h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.own-number,
	.own-then {
		margin: 0;
	}
	.own-number {
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
	}
	.own-then {
		color: var(--text-2);
	}
	/* Body: the brief | Activity. */
	/* Two columns down to a window of about 960 px (29 Dec): the brief gives way first, from 604 px,
	   so Activity keeps about 480. */
	.cols {
		display: grid;
		grid-template-columns: minmax(0, clamp(min(604px, 100% - 500px), 44%, 720px)) minmax(0, 1fr);
		gap: 20px;
		align-items: start;
		padding-top: 14px;
	}
	@container lead (max-width: 899.98px) {
		.cols {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	/* The outcome card at the top of Activity holds in view while the page scrolls; its middle
	   scrolls if it must, Save stays at its foot. */
	.outcome {
		position: sticky;
		top: calc(var(--top) + var(--space-3) + var(--call-pin, 0px));
		z-index: 1;
		min-width: 0;
		margin-bottom: var(--space-2);
		/* Brought into view clear of the top bar (above the brief, round 7). */
		scroll-margin-top: calc(var(--top, 0px) + var(--space-3));
		/* Its height (OutcomeForm's `.form`): the window below where it is sized from
		   (`--outcome-top`, fitToWindow), above what stands at the window's foot. */
		--outcome-max: max(320px, calc(100dvh - var(--outcome-top, 0px) - 16px - var(--page-bottom, 0px)));
	}
	:global(html[data-call-card][data-call-head]) .outcome {
		--call-pin: calc(var(--call-card-h) + var(--space-3));
	}
	:global(html:not([data-call-dock])) .outcome {
		padding-bottom: var(--call-space, 0px);
	}
	.keys {
		margin: 0;
		padding-left: var(--space-5);
		display: grid;
		gap: var(--space-1);
	}

	/* ---- Phone ---- */
	@media (max-width: 767px) {
		.qwrap {
			margin: calc(-1 * var(--space-4)) calc(-1 * var(--space-4)) var(--space-3);
		}
		.hd {
			flex-wrap: wrap;
			gap: 4px 10px;
			padding-bottom: var(--space-1);
			border-bottom: 0;
		}
		.who {
			flex-basis: 100%;
		}
		.side {
			flex-basis: 100%;
			justify-content: flex-start;
			margin-left: 0;
		}
		/* The number's first digit under the name's first letter: its button's own 4 px padding
		   set it in (round 6, 8.8). */
		.side :global(.num-btn) {
			margin-inline-start: calc(-1 * var(--space-1));
		}
		.title {
			flex-wrap: wrap;
		}
		/* A phone shows the whole name, however many lines. */
		h1 {
			display: block;
			white-space: normal;
		}
		.ptabs {
			display: flex;
			gap: var(--space-1);
			margin: var(--space-2) calc(-1 * var(--space-4)) 0;
			padding: 0 10px;
			border-bottom: 1px solid var(--border);
		}
		.ptab {
			min-height: var(--hit);
			padding: 0 var(--space-3);
			border: 0;
			border-bottom: 2px solid transparent;
			background: none;
			color: var(--text-2);
			font: var(--t-strong);
			cursor: pointer;
		}
		.ptab[aria-selected='true'] {
			color: var(--text-strong);
			border-bottom-color: var(--text-strong);
		}
		.cols {
			padding-top: 10px;
		}
		/* The lead's bar, where the app's bottom menu stands (the same height, so what stands on
		   the bottom bar stands on it). */
		.pspace {
			height: calc(var(--bottom-bar) + env(safe-area-inset-bottom));
		}
		/* With the keyboard up the bar is hidden; the room at the foot is what the keyboard covers
		   (as the app's bottom bar does), so the last field can be scrolled up above it. */
		:global(html[data-keyboard]) .pspace {
			height: max(var(--keyboard-cover, 0px), calc(var(--bottom-bar) + env(safe-area-inset-bottom)));
		}
		.pbar {
			position: fixed;
			inset: auto 0 0;
			z-index: var(--z-sticky);
			display: grid;
			/* Call and Log outcome share the width, each on one line (UI audit, 23 Dec). */
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) var(--hit);
			gap: var(--space-2);
			align-items: center;
			/* Exactly the bottom menu's height, whatever the font: the call strip, the toasts and the
			   page's end room (`.pspace`) all stand on `--bottom-bar-space`, so a bar that grew with
			   its content (CI's Linux fonts: 7 px) left them off it. */
			box-sizing: border-box;
			height: calc(var(--bottom-bar) + env(safe-area-inset-bottom));
			padding: 0 12px env(safe-area-inset-bottom);
			border-top: 1px solid var(--border);
			background: var(--surface-1);
		}
		.pbar > :global(.btn) {
			min-height: var(--hit);
			padding: 0 var(--space-2);
			white-space: nowrap;
		}
		.pbar :global(.btn.icon) {
			border: 1px solid var(--control-line);
		}
		:global(html[data-dialog-open]) .pbar,
		.pbar.hidden {
			display: none;
		}
	}
	@media (max-width: 767px) and (max-height: 479px) {
		.pspace {
			display: none;
		}
		.pbar {
			position: static;
		}
	}
</style>
