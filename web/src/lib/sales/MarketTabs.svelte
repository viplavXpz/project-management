<script lang="ts">
	/** "India · N | International · N" beside a table page's title. Each count is one `limit=1`
	 *  request with the page's own search and filters (`query`, without the market); the open tab
	 *  shows the table's own count (`matching`) once it has one. */
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { MARKETS, marketLabel, type Market } from '$lib/sales/market';
	import { toAddress } from '$lib/ui/table/view';
	import { formatCount } from '$lib/ui/table/rows.svelte';
	import { tabFilter, type MarketTable } from './market-tabs';

	let { value, table, query, matching = null, onpick }: {
		value: Market;
		table: MarketTable;
		query: string;
		matching?: number | null;
		onpick: (to: Market) => void;
	} = $props();

	let counts = $state<Partial<Record<Market, number | null>>>({});
	let stale = $state(0);

	$effect(() => {
		void stale;
		const base = query;
		let current = true;
		for (const m of MARKETS) {
			const p = new URLSearchParams(base);
			for (const [k, v] of toAddress({ sort: null, filters: [tabFilter(m, table)] })) p.append(k, v);
			p.set('limit', '1');
			api(fetch, `/api/sales/${table}?${p}`)
				.then(async (res) => (res.ok ? ((await res.json()) as { matching?: number | null }).matching : null))
				.catch(() => null)
				.then((n) => {
					if (current) counts[m] = n ?? null;
				});
		}
		return () => (current = false);
	});

	onMount(() => {
		let wait: ReturnType<typeof setTimeout> | undefined;
		const off = onLive(['sales_today', 'sales_person'], () => {
			clearTimeout(wait);
			wait = setTimeout(() => stale++, 600);
		});
		return () => (off(), clearTimeout(wait));
	});

	const shown = (m: Market) => (m === value ? (matching ?? counts[m]) : counts[m]);
</script>

<div class="markets" role="group" aria-label="Market">
	{#each MARKETS as m (m)}
		{@const n = shown(m)}
		<button type="button" class="btn quiet choice num" aria-pressed={value === m} onclick={() => onpick(m)} data-testid="market-{m}">
			{marketLabel(m)}{n === null || n === undefined ? '' : ` · ${formatCount(n)}`}
		</button>
	{/each}
</div>

<style>
	.markets {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
