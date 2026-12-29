<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { onMount, tick } from 'svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Field from '$lib/ui/Field.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { readingToResume, recount, result, startImport } from '$lib/sales/imports/api';
	import ImportStart from '$lib/sales/imports/ImportStart.svelte';
	import ImportsList from '$lib/sales/imports/ImportsList.svelte';
	import ListOrder from '$lib/sales/imports/ListOrder.svelte';
	import MappingFold from '$lib/sales/imports/MappingFold.svelte';
	import PreviewCounts from '$lib/sales/imports/PreviewCounts.svelte';
	import MarketChoice from '$lib/sales/imports/MarketChoice.svelte';
	import type { Market } from '$lib/sales/market';
	import { canStart, mappingErrors } from '$lib/sales/imports/mapping';
	import type { Counts, ImportPreview, ImportRecount, Mapping } from '$lib/sales/imports/types';

	let { data } = $props();

	// The three steps: choose (nothing yet), check (a preview), then start.
	let preview = $state<ImportPreview | null>(null);
	let mapping = $state<Mapping>([]);
	let listName = $state('');
	let market = $state<Market | ''>('');
	let marketMissing = $state(false);
	let counts = $state<Counts | null>(null);
	let problems = $state<string[]>([]);
	let summary = $state<string[]>([]);
	let message = $state('');
	let busy = $state(false);
	// The calling order comes first; the form opens on the button (or by `?new=1`, "Try another file").
	let bringing = $state(page.url.searchParams.get('new') === '1');
	// An Apollo list still being read opens the form again, so the wait goes on.
	onMount(() => {
		if (readingToResume(data.apolloSetUp)) bringing = true;
	});

	const isFile = $derived(!!preview && preview.columns.length > 0);
	const mappingProblems = $derived(isFile ? mappingErrors(mapping) : []);
	const shownProblems = $derived(isFile ? problems.filter((p) => !mappingProblems.includes(p)) : problems);
	const ready = $derived(!!preview && (!isFile || canStart(mapping)) && !busy);

	function begin(p: ImportPreview) {
		preview = p;
		mapping = p.columns.map((c) => c.target);
		listName = p.suggested_list_name;
		market = p.suggested_market ?? '';
		marketMissing = false;
		counts = p.counts;
		summary = p.summary ?? [];
		problems = p.problems;
		message = '';
	}

	function cancel() {
		preview = null;
		message = '';
	}

	// The counts follow the mapping (one call after a short rest, not a timer loop).
	let rest: ReturnType<typeof setTimeout> | null = null;
	let asked = 0;
	$effect(() => {
		const p = preview;
		const m = mapping.slice();
		if (!p) return;
		if (isFile && !canStart(m)) return;
		if (rest) clearTimeout(rest);
		const mine = ++asked;
		rest = setTimeout(async () => {
			const r = await result<ImportRecount>(() => recount(fetch, p.token, isFile ? m : null));
			if (mine !== asked) return;
			if (r.ok) {
				counts = r.data.counts;
				summary = r.data.summary ?? [];
				problems = r.data.problems;
			}
		}, 250);
		return () => {
			if (rest) clearTimeout(rest);
		};
	});

	async function start() {
		if (!preview || !ready) return;
		const chosen = market;
		if (!chosen) {
			marketMissing = true;
			// Start is pressed from the sticky bar: bring the question it waits for into view.
			await tick();
			document.getElementById('import-market-choice')?.scrollIntoView({ block: 'center' });
			return;
		}
		busy = true;
		message = '';
		const r = await result<{ id: string }>(() =>
			startImport(fetch, preview!.token, listName, isFile ? mapping : null, chosen)
		);
		busy = false;
		if (r.ok) await goto(`/sales/imports/${r.data.id}`);
		else message = r.message;
	}
</script>

<svelte:head><title>Imports · Sales</title></svelte:head>

<PageHeader title="Imports" meta="Bring in a list from Apollo or a spreadsheet. Nothing is added until you start.">
	{#snippet side()}
		{#if !preview}
			<button type="button" class={bringing ? 'btn quiet' : 'btn'} aria-expanded={bringing} onclick={() => (bringing = !bringing)} data-testid="import-open">
				{bringing ? 'Close' : 'Bring in a list'}
			</button>
		{/if}
	{/snippet}
</PageHeader>

{#if !preview}
	{#if bringing}<ImportStart onpreview={begin} apolloSetUp={data.apolloSetUp} />{/if}
{:else}
	<section class="step" aria-labelledby="check-h" data-testid="import-check-step">
		<div class="rows">
			<h2 id="check-h">{preview.file_name ?? 'Apollo list'}: {preview.rows.toLocaleString('en-US')} rows</h2>
			{#if counts}
				<PreviewCounts {counts} {summary} />
			{/if}
			<Field label="List name" hint="People of this import are put on this list.">
				{#snippet children(a)}
					<input class="input" type="text" maxlength="120" bind:value={listName} {...a.input} data-testid="import-list-name" />
				{/snippet}
			</Field>
			<div id="import-market-choice">
				<MarketChoice bind:value={market} suggested={preview.suggested_market ?? null} missing={marketMissing && !market} />
			</div>
			{#if isFile}
				<div class="fold"><MappingFold columns={preview.columns} bind:mapping /></div>
			{/if}
			{#if shownProblems.length}
				<section class="problems" aria-labelledby="problems-h" data-testid="import-problems">
					<h3 id="problems-h">Problems by row</h3>
					<ul>
						{#each shownProblems as p (p)}<li>{p}</li>{/each}
					</ul>
				</section>
			{/if}
		</div>
		<!-- Stays at the window's foot while the columns are checked; why Start waits stands with it. -->
		<div class="bar" data-bottom-bar data-testid="import-bar">
			{#if mappingProblems.length}
				<div id="import-why">
					{#each mappingProblems as p (p)}<p class="err" role="alert">{p}</p>{/each}
				</div>
			{/if}
			<FormMessage {message} />
			<div class="actions">
				<button type="button" class="btn" aria-disabled={ready ? undefined : 'true'} aria-describedby={!ready && mappingProblems.length ? 'import-why' : undefined} onclick={start} data-testid="import-start">
					{busy ? 'Starting' : 'Start import'}
				</button>
				<button type="button" class="btn quiet" onclick={cancel}>Choose another</button>
			</div>
		</div>
	</section>
{/if}

<!-- The calling order first; the past imports folded under it (the owner, 27 Dec 2026). -->
<ListOrder lists={data.lists} />
<ImportsList imports={data.imports} />

<style>
	.step {
		margin-bottom: var(--space-6);
	}
	.rows {
		display: grid;
		gap: var(--space-4);
		margin-bottom: var(--space-4);
	}
	h2 {
		margin: 0;
	}
	.bar {
		position: sticky;
		bottom: var(--page-bottom);
		z-index: var(--z-sticky);
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) 0;
		background: var(--bg);
		border-top: 1px solid var(--border);
	}
	/* A focused control is never brought to rest under the bar. */
	:global(html:has([data-testid='import-bar'])) {
		scroll-padding-bottom: calc(88px + var(--page-bottom));
	}
	.err {
		margin: 0;
		color: var(--danger);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	/* 400% zoom or a phone on its side: a stuck bar would eat the page. */
	@media (max-height: 479px) {
		.bar {
			position: static;
		}
	}
	.problems h3 {
		margin: 0 0 var(--space-1);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.problems ul {
		margin: 0;
		padding-left: var(--space-5);
		color: var(--text-2);
	}
</style>
