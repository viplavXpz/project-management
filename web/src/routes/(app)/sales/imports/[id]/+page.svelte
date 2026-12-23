<script lang="ts">
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { api } from '$lib/api/client';
	import ImportProgress from '$lib/sales/imports/ImportProgress.svelte';
	import ReviewQueue from '$lib/sales/imports/ReviewQueue.svelte';
	import ApolloFetchButton from '$lib/sales/imports/ApolloFetchButton.svelte';
	import ApolloFetchProgress from '$lib/sales/imports/ApolloFetchProgress.svelte';
	import { invalidateAll } from '$app/navigation';
	import { n } from '$lib/sales/imports/counts';
	import type { ImportPersonLine } from '$lib/sales/imports/types';

	let { data } = $props();

	// People after the first page, added by "Show more" (the first page follows the live data).
	let more = $state<ImportPersonLine[]>([]);
	let cursor = $state<string | null | undefined>(undefined);
	let loading = $state(false);

	const people = $derived([...data.people, ...more]);
	const next = $derived(cursor === undefined ? data.nextCursor : cursor);

	async function showMore() {
		if (loading || !next) return;
		loading = true;
		try {
			const res = await api(fetch, `/api/sales/imports/${data.job.id}/people?kind=created&cursor=${next}`);
			if (res.ok) {
				const page = (await res.json()) as { items: ImportPersonLine[]; next_cursor: string | null };
				more = [...more, ...page.items];
				cursor = page.next_cursor;
			}
		} finally {
			loading = false;
		}
	}

	const meta = $derived(
		data.job.source === 'apollo' ? 'From Apollo' : `From ${data.job.file_name ?? 'a file'}`
	);
</script>

<svelte:head><title>{data.job.list_name ?? 'Import'} · Imports · Sales</title></svelte:head>

<PageHeader title={data.job.list_name ?? 'Import'} {meta} parent={{ label: 'Imports', href: '/sales/imports' }} />

<ImportProgress job={data.job} />

{#if data.apollo && (data.job.state === 'done' || data.apollo.fetch)}
	<section class="apollo" aria-labelledby="apollo-h" data-testid="import-apollo">
		<h2 id="apollo-h" class="sr-only">Numbers and emails</h2>
		{#if data.apollo.fetch}<ApolloFetchProgress fetch={data.apollo.fetch} />{/if}
		{#if data.job.state === 'done' && data.apollo.fetch?.state !== 'running'}
			<p class="act">
				<ApolloFetchButton target={{ import_id: data.job.id }} notSetUp={!data.apollo.set_up} onstarted={() => void invalidateAll()} />
			</p>
		{/if}
	</section>
{/if}

{#if data.job.review_open > 0}
	<ReviewQueue importId={data.job.id} items={data.review} open={data.job.review_open} safeCount={data.safeCount} market={data.reviewMarket} />
{/if}

<!-- An import that added nobody has no people to list: the warning above says so once. -->
{#if !(data.job.state === 'done' && data.job.created === 0)}
<div id="import-people">
	<List label="People added" count={data.job.created} testid="import-people">
		{#each people as p (p.id)}
			<ListRow
				name={p.name}
				href={`/sales/people/${p.id}`}
				detail={[p.company_name, p.phone].filter(Boolean).join(', ')}
				testid="import-person"
			>
				{#snippet status()}<span>{p.status_label ?? p.status}{p.assigned ? '' : ', waiting for an SDR'}</span>{/snippet}
			</ListRow>
		{/each}
		{#snippet empty()}<EmptyState line={data.job.state === 'running' ? 'Nobody yet.' : 'This import added nobody.'} />{/snippet}
	</List>
	{#if next}
		<p class="more">
			<button type="button" class="btn quiet" aria-disabled={loading ? 'true' : undefined} onclick={showMore}>
				{loading ? 'Loading' : `Show more (${n(data.job.created - people.length)} left)`}
			</button>
		</p>
	{/if}
</div>
{/if}

<style>
	.apollo {
		display: grid;
		gap: var(--space-2);
		margin: var(--space-4) 0;
	}
	.act {
		margin: 0;
	}
	.more {
		margin: var(--space-3) 0 0;
	}
</style>
