<script lang="ts">
	// Owner: sales redesign, Part 3. The lead page: who and what is next at the top, the history on
	// the left, the outcome form on the right (a sheet on a phone), the details, company, calls,
	// WhatsApp and email as tabs under them. Call is the page's one main button.
	//
	// Opened from Today (`?queue=today`), the calling layout (UI redesign, Part 4): Today's queue as
	// a column at its left (`QueueColumn`, a line under the header on a phone), Save and next
	// going to the queue's next lead; the sidebar folds by itself under 1,500 px while the column
	// is open (`callingLayout`; the rule is `foldsByItself`). The call (the dock, the card) lives in
	// the app layout, so moving from lead to lead never cuts it.
	import { onMount, tick, untrack } from 'svelte';
	import { goto, invalidate, replaceState } from '$app/navigation';
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import { clearToasts } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { callItem, fromMyPhone, offlineChoice } from '$lib/sales/calls/menu';
	import { phone } from '$lib/sales/calls/phone.svelte';
	import PhoneOffline from '$lib/sales/calls/PhoneOffline.svelte';
	import { callBeside, callDock, dockSlot, roomOf } from '$lib/sales/calls/space';
	import { QUEUE_FOLD_KEY, inQueue, queueFoldKept, queueHref } from '$lib/sales/day/calling-queue';
	import { QueueFeed } from '$lib/sales/day/queue-feed.svelte';
	import QueueColumn from '$lib/sales/day/QueueColumn.svelte';
	import QueueLine from '$lib/sales/day/QueueLine.svelte';
	import { callingLayout } from '$lib/shell/fold.svelte';
	import CallsTab from '$lib/sales/calls/CallsTab.svelte';
	import { clockMinutes, shouldAutoCall, showTheirTime, triesLine } from '$lib/sales/day/today';
	import BookMeeting from '$lib/sales/google/BookMeeting.svelte';
	import EmailTab from '$lib/sales/google/EmailTab.svelte';
	import MeetingLine from '$lib/sales/google/MeetingLine.svelte';
	import SendBrochure from '$lib/sales/google/SendBrochure.svelte';
	import MoveDialog from '$lib/sales/people/MoveDialog.svelte';
	import { canAssign, ownerText } from '$lib/sales/people/assign';
	import WhatsAppTab from '$lib/sales/whatsapp/WhatsAppTab.svelte';
	import CompanyPeople from '$lib/sales/people/CompanyPeople.svelte';
	import { sdrText } from '$lib/sales/followups';
	import { callText, callTone, lastNote, nextStep } from '$lib/sales/people/lead';
	import { localTime } from '$lib/sales/people/local-time';
	import NoteBox from '$lib/sales/people/NoteBox.svelte';
	import OutcomeForm from '$lib/sales/people/OutcomeForm.svelte';
	import PersonHeader from '$lib/sales/people/PersonHeader.svelte';
	import Timeline from '$lib/sales/people/Timeline.svelte';
	import type { TimelinePage } from '$lib/sales/people/types';
	import { repZone } from '$lib/sales/rep-zone';
	import { whatsappHref, whatsappItem } from '$lib/sales/whatsapp/menu';
	import { wrapUp } from '$lib/sales/wrapup.svelte';
	import SheetHangUp from '$lib/sales/calls/SheetHangUp.svelte';

	let { data } = $props();
	provideMutator();

	const person = $derived(data.person);
	// Keyed on the id, not the object: a live hint reloads the same person, and that must not close
	// an outcome being written by hand (or what the page asked) on it.
	const personId = $derived(person.id);
	// ?tab= opens a section straight away (the WhatsApp button sends ?tab=whatsapp&compose=1).
	const OPENABLE = ['details', 'calls', 'whatsapp', 'email', 'company'];
	const asked = page.url.searchParams.get('tab');
	let tab = $state(asked && OPENABLE.includes(asked) ? asked : 'details');
	$effect(() => {
		const t = page.url.searchParams.get('tab');
		if (t && OPENABLE.includes(t)) tab = t;
	});
	let tabsEl: HTMLElement | undefined = $state();
	async function openTab(t: string, scroll = true) {
		tab = t;
		await tick();
		if (scroll) tabsEl?.scrollIntoView({ block: 'start', behavior: 'smooth' });
	}

	// Older timeline entries, fetched on request; a reload starts again from the newest.
	let older = $state<TimelinePage['items']>([]);
	let before = $state<string | null>(null);
	let loadingOlder = $state(false);
	$effect(() => {
		older = [];
		before = data.timeline.next_before;
	});
	const entries = $derived([...data.timeline.items, ...older]);

	async function showOlder() {
		if (!before || loadingOlder) return;
		loadingOlder = true;
		try {
			const res = await api(fetch, `/api/sales/people/${person.id}/timeline?limit=30&before=${encodeURIComponent(before)}`);
			if (res.ok) {
				const next = (await res.json()) as TimelinePage;
				older = [...older, ...next.items];
				before = next.next_before;
			}
		} finally {
			loadingOlder = false;
		}
	}

	// The status by its name, never its code alone.
	const label = $derived(person.status_label ?? '');

	// What a live hint about this person refetches is the page's own key (`depends` in the load).
	$effect(() => onLive(['sales_person'], () => void invalidate(`app:sales_person:${person.id}`)));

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
	let bookOpen = $state(false);
	let booked = $state(0);
	let brochure: ReturnType<typeof SendBrochure> | undefined = $state();
	let details: ReturnType<typeof PersonHeader> | undefined = $state();

	// ---- Call, WhatsApp, Email ----
	const mainPhone = $derived(person.phones.find((p) => p.is_main) ?? person.phones[0]);
	const personRef = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out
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
	// A greyed Call says why beside it (A11Y-5), never in a title only.
	const callReason = $derived(!call ? 'No number to call' : call.disabled && !offline ? call.reason : undefined);
	function pressCall() {
		cancelAutoCall();
		if (offline) offlineAsked = true;
		else call?.run();
	}

	// "Call" on a row of Today (or "Start calling") opens this page with ?call=1: dial once the
	// phone knows how (in the browser, or from the rep's own phone). Anything the rep does by hand
	// first (Call, Call from my phone) takes its place: the page never dials the lead again.
	let autoCalledFor: string | null = null;
	function cancelAutoCall() {
		autoCalledFor = personId;
		if (!shouldAutoCall(page.url.searchParams)) return;
		const url = new URL(page.url.href);
		url.searchParams.delete('call');
		replaceState(url.pathname + url.search, page.state);
	}
	$effect(() => {
		if (autoCalledFor === personId || !shouldAutoCall(page.url.searchParams)) return;
		const s = phone.state;
		const ready = s.configKnown && (!s.calling || s.narrow || s.dock !== 'offline');
		// In the calling layout the queue is read first: once called, a lead leaves Today's
		// sections, and a first read after the call would list it last, under "Done today".
		if (!ready || !call || (queued && !feed.ready && !feed.failed)) return;
		cancelAutoCall();
		if (!call.disabled) call.run();
	});

	// ---- The outcome form ----
	const pending = $derived(wrapUp.pending);
	const pendingHere = $derived(pending && pending.personId === person.id ? pending : null);
	let manual = $state(false);
	let formDirty = $state(false);
	const formOpen = $derived(pendingHere !== null || manual);
	$effect(() => {
		void personId;
		manual = false;
	});
	let narrow = $state(false);

	// ---- The calling layout (opened from Today) ----
	const queued = $derived(inQueue(page.url.searchParams));
	const feed = new QueueFeed();
	$effect(() => {
		if (!queued) return;
		return untrack(() => feed.start({ preview: !!data.me.preview_of }));
	});
	// The column's fold button: for this tab's session. Read once mounted: the server cannot know
	// it, and the first drawing must match the server's.
	let queueFolded = $state(false);
	onMount(() => {
		queueFolded = queueFoldKept();
	});
	function foldQueue(folded: boolean) {
		queueFolded = folded;
		try {
			sessionStorage.setItem(QUEUE_FOLD_KEY, String(folded));
		} catch {
			// Not kept: folded for this page.
		}
	}
	const columnShown = $derived(queued && !narrow);
	/** The queue column is open: the call card docks at its foot (R44). */
	const docked = $derived(columnShown && !queueFolded);
	// Said at once in the browser (before any effect), so the sidebar never opens for a moment
	// between 1,200 and 1,500 px; the effect below keeps it right after that.
	if (browser) callingLayout.open = untrack(() => queued) && !matchMedia('(max-width: 767px)').matches && !queueFoldKept();
	$effect(() => {
		callingLayout.open = columnShown && !queueFolded;
		return () => {
			callingLayout.open = false;
		};
	});
	/** Save and next in the calling layout: the queue's next lead, in the calling layout. */
	async function queueNext(id: string): Promise<string | null> {
		const n = await feed.nextAfter(id);
		return n ? queueHref(n.id) : null;
	}
	onMount(() => {
		const q = window.matchMedia('(max-width: 767px)');
		const set = () => (narrow = q.matches);
		set();
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});

	// ---- The summary row ----
	const tries = $derived(triesLine(person.tries, person.tries_max));
	const note = $derived(lastNote(person.last_note));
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
	const theirTime = $derived(person.time_zone ? localTime(person.time_zone) : '');
	const showTime = $derived(theirTime !== '' && clockMinutes(theirTime) !== null && showTheirTime(theirTime, localTime(repZone.zone)));
	const metaParts = $derived(
		[canSeeAll ? `Owner: ${ownerText(person)}` : '', sdrText(person), person.location ?? ''].filter(Boolean)
	);

	const menu = $derived<MenuEntry[]>([
		{ label: 'Book meeting', onselect: () => (bookOpen = true) },
		{ label: 'Send brochure', onselect: () => void brochure?.start() },
		...(canMove ? [{ label: 'Move to…', onselect: () => (moving = true) }] : []),
		{
			label: 'Add a number',
			onselect: async () => {
				await openTab('details', false);
				details?.startAdd();
			}
		},
		{ type: 'separator' },
		{
			label: 'Do not contact settings',
			onselect: async () => {
				await openTab('details');
				document.querySelector<HTMLElement>('[data-testid="opt-dnc"]')?.focus();
			}
		}
	]);

	const tabs = $derived([
		{ value: 'details', label: 'Details' },
		...(person.company_id
			? [{ value: 'company', label: `Company · ${person.colleagues.length + 1} ${person.colleagues.length === 0 ? 'person' : 'people'}` }]
			: []),
		{ value: 'calls', label: person.counts.calls ? `Calls ${person.counts.calls}` : 'Calls' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' }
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

<div class="calling" class:queued={columnShown}>
{#if columnShown}
	<div class="queue-side">
		<QueueColumn
			rows={feed.rows}
			current={person.id}
			waiting={pending?.personId ?? null}
			ready={feed.ready}
			failed={feed.failed}
			folded={queueFolded}
			onfold={foldQueue}
			hrefOf={queueHref}
		>
			{#snippet foot()}
				<!-- The phone-offline choice is drawn here while the column is open (it stays after the
				     header in the page, so the keyboard reaches it right after Call). -->
				{#if offlineAsked && offline}<div class="offline-dock" use:dockSlot={'offline'}></div>{/if}
				<!-- R44: the call card and the incoming card stand here while the column is open. -->
				<div class="call-dock" use:callDock></div>
			{/snippet}
		</QueueColumn>
	</div>
{/if}
<div class="lead">
<PageHeader title={person.name} parent={queued ? { label: 'Today', href: '/sales/today' } : { label: 'People', href: '/sales/people' }} exact={queued} {menu}>
	{#snippet status()}
		{#if label}<Status kind="neutral" text={label} />{/if}
	{/snippet}
	{#snippet meta()}
		{#each [person.job_title].filter(Boolean) as job (job)}<span>{job}</span>{' · '}{/each}
		{#if person.company_id && person.company_name}
			<a class="tap" href="/sales/companies/{person.company_id}" data-testid="person-company">{person.company_name}</a>
		{:else if person.company_name}
			<span>{person.company_name}</span>
		{/if}
		{#if showTime}<span data-testid="their-time"> · their time {theirTime}</span>{/if}
		{#if metaParts.length}<span> · {metaParts.join(' · ')}</span>{/if}
	{/snippet}
	{#snippet side()}
		{#if callReason}<span class="call-reason" id="call-reason-{person.id}" data-testid="call-reason">{callReason}</span>{/if}
		<button
			type="button"
			class="btn call"
			class:quiet={callTone(formOpen) === 'quiet'}
			aria-disabled={callReason ? 'true' : undefined}
			aria-describedby={callReason ? `call-reason-${person.id}` : undefined}
			onclick={pressCall}
			data-testid="call-main"
		>
			{callText(call, mainPhone?.e164)}
		</button>
		<button
			type="button"
			class="btn quiet"
			aria-disabled={!wa || wa.disabled ? 'true' : undefined}
			title={wa?.reason}
			onclick={() => {
				if (wa && !wa.disabled)
					void goto(whatsappHref(person.id) + (queued ? '&queue=today' : ''), { shallow: true, replace: true }).then(() =>
						openTab('whatsapp')
					);
			}}
			data-testid="person-whatsapp">WhatsApp</button
		>
		<button type="button" class="btn quiet" onclick={() => void openTab('email')} data-testid="person-email">Email</button>
	{/snippet}
</PageHeader>

{#if queued}
	<div class="phone-line"><QueueLine rows={feed.rows} current={person.id} ready={feed.ready} /></div>
{/if}
{#if offlineAsked && offline}
	<div class="offline-place" class:docked use:roomOf={'--offline-space'}>{@render offlineAsk()}</div>
{/if}

{#if canMove}
	<MoveDialog bind:open={moving} title="Move {person.name}" personIds={[person.id]} />
{/if}
<BookMeeting personId={person.id} bind:open={bookOpen} button={false} onbooked={() => booked++} />
<SendBrochure bind:this={brochure} personId={person.id} button={false} />

{#if person.do_not_contact}<p class="flag" data-testid="dnc">Marked do not contact.</p>{/if}

<dl class="summary" data-testid="lead-summary">
	<div>
		<dt>Next step</dt>
		<dd data-testid="next-step">{next || 'None set'}</dd>
	</div>
	{#if tries}
		<div>
			<dt>Tries</dt>
			<dd data-testid="tries">{tries}</dd>
		</div>
	{/if}
	{#if note}
		<div class="note">
			<dt>Last note</dt>
			<dd data-testid="last-note">{note}</dd>
		</div>
	{/if}
</dl>
<div class="meetings">
	<MeetingLine
		personId={person.id}
		fromStatus={person.meeting_at ? { at: person.meeting_at, remarks: person.meeting_remarks } : null}
		version={booked}
	/>
</div>

<div class="body">
	<section class="history" aria-labelledby="history-h">
		<h2 id="history-h">History</h2>
		<!-- Kept while the sheet is open (it lies over it), so Escape gives the focus back to it. -->
		{#if narrow}
			<button type="button" class="btn quiet log" onclick={() => (manual = true)} data-testid="log-outcome">Log an outcome</button>
		{/if}
		<NoteBox personId={person.id} />
		<Timeline items={entries} more={before !== null} onmore={showOlder} busy={loadingOlder} />
	</section>

	{#if !narrow}
		<aside class="outcome" aria-label="Outcome">
			{#if formOpen}
				<!-- R44: a floating call card stands left of the form, never over its choices or Save. -->
				<div use:callBeside={!docked}>
					<OutcomeForm {person} pending={pendingHere} next={queued ? queueNext : undefined} onsave={queued ? (id) => feed.saving(id) : undefined} onclose={() => (manual = false)} />
				</div>
			{:else}
				<button type="button" class="btn quiet" onclick={() => (manual = true)} data-testid="log-outcome">Log an outcome</button>
			{/if}
		</aside>
	{/if}
</div>

{#if narrow}
	<!-- On a phone the form is a sheet over the page. It cannot be dismissed until saved. -->
	<Dialog
		open={formOpen}
		title="Outcome for {person.name}"
		dismissible={pendingHere === null && !formDirty}
		onOpenChange={(o) => {
			if (!o && !pendingHere) manual = false;
		}}
	>
		<OutcomeForm {person} pending={pendingHere} next={queued ? queueNext : undefined} onsave={queued ? (id) => feed.saving(id) : undefined} bind:dirty={formDirty} onclose={() => (manual = false)} />
		<!-- Last, so the sheet's first field keeps the focus on open and Enter never hangs up. -->
		<SheetHangUp />
	</Dialog>
{/if}

<div class="tabs" bind:this={tabsEl}>
	<Tabs bind:value={tab} {tabs} label="Person sections">
		{#snippet panel(value)}
			{#if value === 'details'}
				<PersonHeader bind:this={details} {person} />
			{:else if value === 'calls'}
				<CallsTab personId={person.id} />
			{:else if value === 'whatsapp'}
				<WhatsAppTab personId={person.id} />
			{:else if value === 'email'}
				<EmailTab personId={person.id} />
			{:else if value === 'company' && person.company_id}
				<CompanyPeople people={person.colleagues} companyId={person.company_id} companyName={person.company_name ?? 'this company'} />
			{/if}
		{/snippet}
	</Tabs>
</div>
</div>
</div>

<style>
	/* The calling layout: the 280 px queue at the left of the lead (wide screens only). */
	.calling.queued {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		gap: var(--space-6);
		align-items: start;
	}
	.calling.queued .lead {
		container: lead / inline-size;
	}
	.queue-side {
		align-self: stretch;
	}
	@media (max-width: 767px) {
		.queue-side {
			display: none;
		}
		.calling.queued {
			display: block;
		}
	}
	@media (min-width: 768px) {
		.phone-line {
			display: none;
		}
	}
	/* The greyed Call: readable (A11Y-5), outlined like a quiet button, its reason beside it. */
	.call[aria-disabled='true'] {
		opacity: 1;
		background: transparent;
		color: var(--text-2);
		border-color: var(--control-line);
	}
	.offline-place {
		display: flow-root;
	}
	.offline-dock {
		height: var(--offline-space, 0px);
	}
	/* Drawn at the queue column's foot, above the call card's place (R44), the column's width. */
	@media (min-width: 768px) {
		:global(html[data-offline-dock]) .offline-place.docked {
			position: fixed;
			left: var(--offline-dock-left);
			width: var(--offline-dock-width);
			bottom: var(--offline-dock-bottom);
			z-index: var(--z-popover);
		}
		.offline-place.docked :global(.offline) {
			margin: 0;
		}
	}
	.call-dock {
		height: max(0px, calc(var(--call-space, 0px) - var(--space-6)));
	}
	/* A card floating at the bottom right where the history has no room for it (R44): the form
	   keeps the card's room at its foot. */
	:global(html:not([data-call-dock])) .outcome {
		padding-bottom: var(--call-space, 0px);
	}
	.call-reason {
		font: var(--t-label);
		color: var(--text-2);
		max-width: 16rem;
	}
	.flag {
		margin: 0 0 var(--space-3);
		color: var(--danger);
		font: var(--t-strong);
	}
	.summary {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-7);
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.summary > div {
		min-width: 0;
	}
	.summary .note {
		flex: 1 1 18rem;
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.meetings:not(:empty) {
		margin: 0 0 var(--space-4);
	}
	.body {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(22rem, 26rem);
		gap: var(--space-6);
		align-items: start;
		margin-bottom: var(--space-6);
	}
	.history h2 {
		margin: 0 0 var(--space-3);
		font: var(--t-strong);
	}
	.outcome {
		position: sticky;
		top: calc(var(--top) + var(--space-4));
		min-width: 0;
	}
	.log {
		margin-bottom: var(--space-3);
	}
	@media (max-width: 1023px) {
		.calling:not(.queued) .body {
			grid-template-columns: minmax(0, 1fr);
		}
		.calling:not(.queued) .outcome {
			position: static;
		}
	}
	/* Beside the queue the lead is narrower than the window says: the outcome form keeps its
	   column beside the history while the lead has room for both (1,280 px with the column). */
	@container lead (max-width: 743px) {
		.body {
			grid-template-columns: minmax(0, 1fr);
		}
		.outcome {
			position: static;
		}
	}
</style>
