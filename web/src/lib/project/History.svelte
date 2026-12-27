<!--
	The studio's project history (Plan 3B D10): newest first under month headings, the day and time,
	what kind of event it is, the sentence, the note or reason, and a text badge on decisions the studio
	recorded for the client (never colour alone). A row of filters narrows a long list. Every entry has
	`id="entry-{id}"` so a link can point at it (Plan 6 D14; Plan 7's messages link here).
-->
<script lang="ts">
	import { istToday, instantDay, istTime, rowDay } from '$lib/format';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { CORRECTION_HELP } from '$lib/help/links';
	import { historyLine } from './history';
	import { HISTORY_FILTERS, KIND_WORDS, inFilter, monthHeading, type HistoryFilter, type HistoryKind } from './history-view';
	import type { HistoryEntryClient, HistoryEntryStudio, HistoryTrace } from './types';

	let {
		entries,
		audience,
		traces = [],
		correctionLink = false,
		projects = {}
	}: {
		entries: (HistoryEntryClient | HistoryEntryStudio)[];
		audience: 'client' | 'studio';
		traces?: HistoryTrace[];
		/** Under each recorded entry, a quiet "Correct this entry" that says the rule (gate P-1; studio readers who
		 *  may open it). */
		correctionLink?: boolean;
		/** The client home: each entry's project (by entry id), as a prefix linking to its place. */
		projects?: Record<string, { name: string; href: string }>;
	} = $props();

	const today = istToday();
	let filter = $state<HistoryFilter>('all');
	let correcting = $state(false);

	type Row = { id: string; entry: boolean; day: string; time: string; kind?: HistoryKind; recorded: boolean; text: string; detail?: string };
	const rows = $derived.by(() => {
		const out: Row[] = entries.map((entry) => ({
			id: entry.id,
			entry: true,
			day: entry.happened_on,
			// The moment it was written down, on the studio's clock; a backdated entry says so in its sentence.
			time: entry.at ? `${istTime(entry.at)}${instantDay(entry.at) === entry.happened_on ? '' : ' (recorded later)'}` : '',
			kind: entry.kind,
			recorded: !!entry.on_behalf,
			...historyLine(entry, audience)
		}));
		// A trace goes in front of the first entry that is not newer than it: the API's order holds.
		for (const t of traces) {
			const at = out.findIndex((r) => r.day <= t.day);
			out.splice(at < 0 ? out.length : at, 0, { id: t.id, entry: false, day: t.day, time: '', recorded: false, text: t.text });
		}
		return out;
	});
	const shown = $derived(rows.filter((r) => inFilter(r.kind, filter)));
	/** The rows with a month heading wherever the month changes. */
	const laid = $derived.by(() => {
		const out: ({ month: string } | { row: Row })[] = [];
		let last = '';
		for (const row of shown) {
			const m = monthHeading(row.day);
			if (m !== last) out.push({ month: m });
			last = m;
			out.push({ row });
		}
		return out;
	});
	const badge = $derived(audience === 'client' ? 'Added by the studio' : 'Recorded for the client');
</script>

{#if rows.length}
	<div class="filters" role="group" aria-label="Show">
		{#each HISTORY_FILTERS as f (f.value)}
			<button type="button" class="btn quiet small choice" aria-pressed={filter === f.value} onclick={() => (filter = f.value)}>{f.label}</button>
		{/each}
	</div>
	{#if shown.length === 0}
		<EmptyState line="Nothing under this filter." />
	{/if}
	<ol class="history">
		{#each laid as item, i (('month' in item ? 'm:' + item.month + i : 'r:' + item.row.id))}
			{#if 'month' in item}
				<li class="month" aria-hidden="true">{item.month}</li>
			{:else}
				{@const row = item.row}
				<li id={row.entry ? `entry-${row.id}` : undefined}>
					<div class="when">
						<time datetime={row.day}>{rowDay(row.day, today)}</time>
						{#if row.time}<span class="at">{row.time}</span>{/if}
					</div>
					<div class="what">
						<!-- The badge stands in the wide column: in the date's it wrapped into an oval that looked
						     like a button (UI audit 23 Dec, 41). -->
						{#if row.kind || row.recorded}
							<p class="kind">
								{#if row.kind}<span>{KIND_WORDS[row.kind]}</span>{/if}
								{#if row.recorded}<span class="badge">{badge}</span>{/if}
							</p>
						{/if}
						<p class="line">
							{#if projects[row.id]}<a class="project" href={projects[row.id].href}>{projects[row.id].name}</a>{': '}{/if}{row.text}
						</p>
						{#if row.detail}
							<p class="detail muted">{row.detail}</p>
						{/if}
						{#if row.recorded && correctionLink && audience === 'studio'}
							<p class="detail"><button type="button" class="btn text small" data-testid="history-correct-link" onclick={() => (correcting = true)}>Correct this entry<span class="sr-only"> from {rowDay(row.day, today)}</span></button></p>
						{/if}
					</div>
				</li>
			{/if}
		{/each}
	</ol>
	<p class="rule" data-testid="history-rule">This is the full record. Entries cannot be edited.</p>
{:else}
	<EmptyState line="Nothing has been decided yet." />
{/if}

<Dialog bind:open={correcting} title="Correct an entry" size="sm">
	<p>A recorded entry is permanent: nobody can edit or delete it, not even an Admin, so the history can be trusted in a dispute.</p>
	<p>A mistake is put right by a new decision that says it is a correction. Start its note with “Correction of the record of” and the day the wrong entry was agreed. Both then stand side by side in the history.</p>
	<div class="ui-dialog__actions">
		<a class="btn quiet" href={CORRECTION_HELP}>Read the steps</a>
		<button type="button" class="btn" onclick={() => (correcting = false)}>Close</button>
	</div>
</Dialog>

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0 0 var(--space-4);
	}
	.history {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.month {
		margin-top: var(--space-3);
		padding-bottom: var(--space-1);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	li:not(.month) {
		display: grid;
		grid-template-columns: 9rem minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
		/* A deep link (#entry-{id}) lands clear of the header. */
		scroll-margin-top: 5rem;
	}
	.when {
		display: grid;
		justify-items: start;
		align-content: start;
		gap: var(--space-1);
	}
	time {
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
	}
	.at {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.kind {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.line,
	.detail {
		margin: 0;
	}
	.project {
		font-weight: 600;
	}
	.detail {
		white-space: pre-line;
		margin-top: var(--space-1);
	}
	.rule {
		margin: var(--space-5) 0 0;
		color: var(--text-2);
	}
	/* A tag, not a button: no edge, one line. */
	.badge {
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		font: var(--t-label);
		color: var(--text);
		white-space: nowrap;
	}
	@media (max-width: 767px) {
		li:not(.month) {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-1);
		}
	}
</style>
