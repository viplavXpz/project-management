<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { api } from '$lib/api/client';
	import ExportButtons from '$lib/export/ExportButtons.svelte';
	import History from '$lib/project/History.svelte';
	import { HISTORY_PAGE, MAX_SEARCH_PAGES, entryIdOf, hasMore } from '$lib/project/history-page';
	import type { HistoryEntryClient, HistoryEntryStudio } from '$lib/project/types';

	import Dialog from '$lib/ui/Dialog.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();
	let exporting = $state(false);

	type Entry = HistoryEntryClient | HistoryEntryStudio;
	// svelte-ignore state_referenced_locally
	let entries = $state<Entry[]>(data.entries);
	// svelte-ignore state_referenced_locally
	let more = $state(hasMore(data.entries.length));
	let loading = $state(false);
	let failed = $state(false);
	/** Pages fetched on top of the first (a deep link gives up after MAX_SEARCH_PAGES in all). */
	let missing = $state(false);
	let announce = $state('');
	let searching = $state(false);
	/** Bumped when another project's history arrives: an older request's answer is dropped. */
	let generation = 0;
	let notice: HTMLElement | undefined = $state();

	async function older(): Promise<boolean> {
		if (loading || !more || entries.length === 0) return false;
		loading = true;
		failed = false;
		const mine = generation;
		try {
			const last = entries[entries.length - 1].id;
			const res = await api(fetch, `/api/projects/${encodeURIComponent(data.id)}/history?before=${encodeURIComponent(last)}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as Entry[];
			if (mine !== generation) return false;
			entries = [...entries, ...page];
			more = hasMore(page.length);
			announce = `${page.length} older ${page.length === 1 ? 'entry' : 'entries'} loaded`;
			return true;
		} catch {
			if (mine === generation) failed = true;
			return false;
		} finally {
			if (mine === generation) loading = false;
		}
	}

	/** Follow `#entry-{id}`: load older pages until the entry is there, at most MAX_SEARCH_PAGES pages in all. */
	async function follow() {
		const id = entryIdOf(location.hash);
		missing = false;
		if (!id) return;
		const mine = generation;
		let pages = Math.max(1, Math.ceil(entries.length / HISTORY_PAGE));
		searching = true;
		while (!entries.some((e) => e.id === id) && more && pages < MAX_SEARCH_PAGES) {
			if (!(await older()) || mine !== generation) {
				searching = false;
				return;
			}
			pages += 1;
		}
		searching = false;
		if (mine !== generation) return;
		await tick();
		const el = document.getElementById(`entry-${id}`);
		if (el) {
			el.scrollIntoView({ block: 'start' });
			el.setAttribute('tabindex', '-1');
			el.focus({ preventScroll: true });
			el.classList.add('target');
		} else {
			// Searching ends here, and the page stays at the top where the notice is (QA-4).
			missing = true;
			await tick();
			window.scrollTo(0, 0);
			notice?.focus({ preventScroll: true });
		}
	}

	// Another project's history reuses this page: start from its own entries (C-6).
	let shownFor = untrack(() => data.id);
	$effect(() => {
		const id = data.id;
		const first = data.entries;
		if (id === shownFor) return;
		shownFor = id;
		untrack(() => {
			generation += 1;
			entries = first;
			more = hasMore(first.length);
			loading = false;
			failed = false;
			missing = false;
			searching = false;
			announce = '';
			void follow();
		});
	});

	onMount(() => {
		void follow();
		const onHash = () => void follow();
		window.addEventListener('hashchange', onHash);
		return () => window.removeEventListener('hashchange', onHash);
	});
</script>

<svelte:head>
	<title>History · {data.name} · Xperienz</title>
</svelte:head>

{#if data.side === 'studio'}
	<PageHeader title="History" parent={{ label: data.name, href: `/projects/${data.id}` }} menu={data.canExport && !data.previewing ? [{ label: 'Export the history', onselect: () => (exporting = true) }] : []} />
{:else}
	<nav class="crumbs" aria-label="Breadcrumb">
		<a href="/projects/{data.id}">{data.name}</a>
		<span aria-hidden="true">›</span>
		<span aria-current="page">History</span>
	</nav>

	<h1>History</h1>
	<p class="muted intro">
		{#if data.side === 'client'}
			Everything decided on this project, newest first, including what the studio recorded for you.
		{:else}
			What the client decided, or the studio recorded for them, and the finals released or taken back, newest first.
		{/if}
	</p>
{/if}

{#if missing}
	<p class="studio-note" role="status" tabindex="-1" bind:this={notice} data-testid="entry-missing">
		This entry is no longer available.
	</p>
{:else if searching}
	<p class="muted" role="status" data-testid="entry-searching">Looking for that entry…</p>
{/if}

{#if data.canExport && !data.previewing}
	<Dialog bind:open={exporting} title="Export the history" description="Use it when you need a copy for a dispute: it carries a fingerprint the audit log keeps.">
		<ExportButtons projectId={data.id} />
		<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={() => (exporting = false)}>Close</button></div>
	</Dialog>
{/if}

<History {entries} audience={data.side} correctionLink={data.canCorrect} />

{#if more}
	<p>
		<button type="button" class="btn secondary older" disabled={loading} onclick={() => older()}>
			{loading ? 'Loading…' : 'Show older'}
		</button>
	</p>
{/if}
{#if failed}
	<p class="muted" role="alert">Could not load older entries. Try again.</p>
{/if}
<p class="visually-hidden" role="status" aria-live="polite">{announce}</p>

<style>
	.crumbs {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		align-items: center;
		margin-bottom: var(--space-3);
		color: var(--text-2);
	}
	.crumbs a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	.intro {
		margin: 0 0 var(--space-5);
		max-width: 70ch;
	}
	.studio-note {
		border-left: 3px solid var(--text-strong);
		padding-left: var(--space-4);
	}
	.older {
		min-height: 44px;
	}
	.visually-hidden {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	:global(li.target) {
		outline: 2px solid var(--focus);
		outline-offset: 4px;
	}
</style>
