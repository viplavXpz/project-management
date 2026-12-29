<script lang="ts">
	// Owner: sales redesign, Part 3. Today as one work queue (design §7.1).
	import { invalidate } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import TodayHeader from '$lib/sales/day/TodayHeader.svelte';
	import TodayQueue from '$lib/sales/day/TodayQueue.svelte';
	import { untrack } from 'svelte';
	import { earliest, nextCrossing, watchClock } from '$lib/sales/day/clock';
	import { atNow, callsMade, firstPerson, heldLine, isShort, newlyListed, nextWake, queueCount, shouldTopUp } from '$lib/sales/day/today';
	import { queueHref } from '$lib/sales/day/calling-queue';
	import { askedRecently, markAsked, tabStore } from '$lib/sales/quiet-asks';
	import { repZone } from '$lib/sales/rep-zone';
	import { wrapUp } from '$lib/sales/wrapup.svelte';
	import { counts } from '$lib/shell/counts.svelte';

	let { data } = $props();

	const today = $derived(data.today);
	// Which rows are held for their lead's calling hours moves with the clock (`clock.ts`): `woke`
	// looks again once a minute, when the tab is shown or focused again (a laptop opened at 09:20)
	// and when a held row's calls_from passes or a callable row's lead reaches 19:00; past such a
	// moment Today is read again, so the server's hold is shown.
	let woke = $state(0);
	let readAt = $state(Date.now());
	$effect(() => {
		void today;
		untrack(() => (readAt = Date.now()));
	});
	const at = $derived.by(() => {
		void woke;
		return atNow(repZone.today());
	});
	const first = $derived(firstPerson(today, at));
	const items = $derived(today.sections.flatMap((s) => s.items));
	const wake = $derived(nextWake(items, at));
	const dueAt = $derived(earliest(wake, nextCrossing(items, readAt, at)));
	$effect(() =>
		watchClock((passed) => {
			woke++;
			if (passed) void invalidate('app:sales_today');
		}, dueAt)
	);
	// Every row left is held: the header says until when, in place of "Open first lead".
	const allHeld = $derived(!first && wake ? heldLine(wake, repZone.zone, new Date(at.now), true) : '');
	const pending = $derived(wrapUp.pending);
	// "4 due now · 8 in the queue" (29 Dec): "due" is the sidebar's own count, the viewer's, so it is
	// left out of a look at a rep's day.
	const waitingCount = $derived(queueCount(today));
	const due = $derived(data.viewing ? null : (counts.value.today?.due ?? null));

	const zone = $derived(repZone.zone);

	// "+6 new leads added" (review 8.5): Today read again (a top-up's live hint) lists fresh leads
	// it did not before. Said until the next read.
	const idsOf = (t: typeof today) => t.sections.filter((s) => s.key === 'fresh').flatMap((s) => s.items.map((i) => i.person_id));
	let listedBefore: Set<string> | null = null;
	let added = $state(0);
	$effect(() => {
		const ids = idsOf(today);
		untrack(() => {
			added = listedBefore ? newlyListed(listedBefore, ids) : 0;
			listedBefore = new Set(ids);
		});
	});

	// A rep who opens Today with too few people asks for fresh leads once; the top-up runs in
	// the background and the page refreshes when its live hint lands. (Asked at most once in ten
	// minutes; a refusal is quiet.) The sales lead and Admin take no fresh leads, and a preview
	// asks for nothing (the API answers a write in a preview with 403: FIND-2).
	const takesLeads = $derived(!data.me?.sales_caps?.includes('sales.see_all'));
	// Changing tabs opens this page again, so the tab remembers when it asked (the server answers
	// "not now", `queued: false`, inside the ten minutes).
	const TOP_UP_MS = 10 * 60_000;
	let asked = false;
	$effect(() => {
		if (asked || !shouldTopUp({ takesLeads, viewing: data.viewing, preview: !!data.me?.preview_of, short: isShort(today) })) return;
		asked = true;
		const key = `top-up:${data.me?.user_id}`;
		if (askedRecently(tabStore(), key, Date.now(), TOP_UP_MS)) return;
		markAsked(tabStore(), key, Date.now());
		void postJson(fetch, '/api/sales/today/top-up', {}).catch(() => {});
	});
</script>

<svelte:head><title>Today · Sales</title></svelte:head>

<PageHeader title="Today">
	{#snippet meta()}<TodayHeader called={callsMade(today)} people={today.called_today} target={today.target} waiting={waitingCount} {due} viewing={data.viewing ? today.rep_name : null} added={data.viewing ? 0 : added} noneLeft={today.none_left} />{/snippet}
	{#snippet side()}
		{#if !data.viewing && pending}
			<!-- In the calling queue, as "Open first lead" (round 4, ux #2: Save and next then went
			     nowhere). -->
			<a class="btn" href={queueHref(pending.personId)} data-testid="open-outcome">Open the outcome</a>
		{:else if !data.viewing && first}
			<!-- Opening a lead never dials (review 8.2): Call (Alt+C) on the lead does, on every lead alike. -->
			<a class="btn" href={queueHref(first)} data-testid="start-calling">Open first lead</a>
		{:else if !data.viewing && allHeld}
			<p class="all-held" role="status" data-testid="all-held">{allHeld}</p>
		{/if}
	{/snippet}
</PageHeader>

{#if !data.viewing && pending}
	<!-- One sentence; the way to the call is the header's one button, "Open the outcome" (round 3,
	     ui #23: a second link said the same). -->
	<p class="waiting" id="outcome-waiting" role="status" data-testid="outcome-waiting">
		{pending.name ? `Your call with ${pending.name} has no outcome yet.` : 'A call has no outcome yet.'} Save it before the next call.
	</p>
{/if}

<TodayQueue
	{today}
	{at}
	{zone}
	readonly={data.viewing}
	preview={!!data.me?.preview_of}
	statuses={data.statuses}
	lostReasons={data.lostReasons}
	choices={data.choices}
	views={data.views}
	me={data.me}
	canShare={!!data.me?.sales_caps?.includes('sales.settings')}
/>

<style>
	.all-held {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
		max-width: 22rem;
	}
	.waiting {
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
</style>
