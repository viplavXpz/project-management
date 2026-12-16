<script lang="ts">
	// Owner: sales redesign, Part 3. Today as one work queue (design §7.1).
	import { postJson } from '$lib/api/client';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import TodayHeader from '$lib/sales/day/TodayHeader.svelte';
	import TodayQueue from '$lib/sales/day/TodayQueue.svelte';
	import { callHref, firstPerson, isShort, shouldTopUp } from '$lib/sales/day/today';
	import { askedRecently, markAsked, tabStore } from '$lib/sales/quiet-asks';
	import { repZone } from '$lib/sales/rep-zone';
	import { wrapUp } from '$lib/sales/wrapup.svelte';
	import { WRAP_UP_FIRST, waitingElsewhere } from '$lib/sales/calls/menu';

	let { data } = $props();

	const today = $derived(data.today);
	const first = $derived(firstPerson(today));
	const pending = $derived(wrapUp.pending);
	// Still listed to call: every section's total (the people already called are not in them).
	const waitingCount = $derived(today.sections.reduce((n, s) => n + s.total, 0));

	const zone = $derived(repZone.zone);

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
	{#snippet meta()}<TodayHeader called={today.called_today} target={today.target} waiting={waitingCount} viewing={data.viewing ? today.rep_name : null} />{/snippet}
	{#snippet side()}
		{#if !data.viewing && pending}
			<a class="btn" href="/sales/people/{pending.personId}" data-testid="open-outcome">Open the outcome</a>
		{:else if !data.viewing && first}
			<a class="btn" href={callHref(first)} data-testid="start-calling">Start calling</a>
		{/if}
	{/snippet}
</PageHeader>

{#if !data.viewing && pending}
	{@const go = waitingElsewhere({ id: '' } as never)}
	<p class="waiting" id="outcome-waiting" role="status" data-testid="outcome-waiting">
		{pending.name ? `Your call with ${pending.name} has no outcome yet.` : 'A call has no outcome yet.'} {WRAP_UP_FIRST}: save it before the next call.
		{#if go}<a href="{go.href}?queue=today" data-testid="waiting-open">{go.label}</a>{/if}
	</p>
{/if}

<TodayQueue
	{today}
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
	.waiting {
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
</style>
