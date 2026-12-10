<script lang="ts">
	// Owner: lane B. Today (design §7.1).
	import { goto } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import TodayHeader from '$lib/sales/day/TodayHeader.svelte';
	import TodayList from '$lib/sales/day/TodayList.svelte';
	import { firstPerson, isShort } from '$lib/sales/day/today';
	import { askedRecently, markAsked, tabStore } from '$lib/sales/quiet-asks';

	let { data } = $props();

	const today = $derived(data.today);
	const first = $derived(firstPerson(today));

	// A rep who opens Today with too few people asks for fresh leads once; the top-up runs in
	// the background and the page refreshes when its live hint lands. (Asked at most once in ten
	// minutes; a refusal is quiet.) The sales lead and Admin take no fresh leads.
	const takesLeads = $derived(!data.me?.sales_caps?.includes('sales.see_all'));
	// Changing tabs opens this page again, so the tab remembers when it asked (the server answers
	// 429 inside the ten minutes).
	const TOP_UP_MS = 10 * 60_000;
	let asked = false;
	$effect(() => {
		if (asked || data.viewing || !takesLeads || !isShort(today)) return;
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
		{#if !data.viewing && first}
			<button type="button" class="btn primary" onclick={() => goto(`/sales/people/${first}`)} data-testid="start-calling">Start calling</button>
		{/if}
	{/snippet}
</PageHeader>

<TodayList sections={today.sections} readonly={data.viewing} />
