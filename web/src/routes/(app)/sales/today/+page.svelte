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

	let { data } = $props();

	const today = $derived(data.today);
	const first = $derived(firstPerson(today));
	// Who was called today and what was set (the server's `done_today`, when it sends it).
	const done = $derived(today.done_today ?? []);
	const pending = $derived(wrapUp.pending);

	const zone = $derived(repZone.zone);

	// A rep who opens Today with too few people asks for fresh leads once; the top-up runs in
	// the background and the page refreshes when its live hint lands. (Asked at most once in ten
	// minutes; a refusal is quiet.) The sales lead and Admin take no fresh leads, and a preview
	// asks for nothing (the API answers a write in a preview with 403: FIND-2).
	const takesLeads = $derived(!data.me?.sales_caps?.includes('sales.see_all'));
	// Changing tabs opens this page again, so the tab remembers when it asked (the server answers
	// 429 inside the ten minutes).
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
	{#snippet meta()}<TodayHeader called={today.called_today} target={today.target} viewing={data.viewing ? today.rep_name : null} />{/snippet}
	{#snippet side()}
		{#if !data.viewing && pending}
			<a class="btn" href="/sales/people/{pending.personId}" data-testid="open-outcome">Open the outcome</a>
		{:else if !data.viewing && first}
			<a class="btn" href={callHref(first)} data-testid="start-calling">Start calling</a>
		{/if}
	{/snippet}
</PageHeader>

{#if !data.viewing && pending}
	<p class="waiting" role="status" data-testid="outcome-waiting">
		{pending.name ? `Your call with ${pending.name} has no outcome yet.` : 'A call has no outcome yet.'} Save it before the next call.
	</p>
{/if}

<TodayQueue sections={today.sections} {zone} {done} readonly={data.viewing} />

<style>
	.waiting {
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
</style>
