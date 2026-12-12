<script lang="ts">
	/**
	 * The project's history for one audience (Plan 3B D10): newest first, the day first, the
	 * sentence, the note or reason, and a text badge on decisions the studio recorded for the
	 * client (never colour alone). Every entry has `id="entry-{id}"` so a link can point at it
	 * (Plan 6 D14; Plan 7's messages link here).
	 */
	import { CORRECTION_HELP } from '$lib/help/links';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { dayText, historyLine } from './history';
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
		/** Under each recorded entry, link the correction document (gate P-1; studio readers who
		 *  may open it). */
		correctionLink?: boolean;
		/** The client home: each entry's project (by entry id), as a prefix linking to its place. */
		projects?: Record<string, { name: string; href: string }>;
	} = $props();

	const rows = $derived.by(() => {
		const out: { id: string; entry: boolean; day: string; recorded: boolean; text: string; detail?: string }[] = entries.map(
			(entry) => ({
				id: entry.id,
				entry: true,
				day: entry.happened_on,
				recorded: !!entry.on_behalf,
				...historyLine(entry, audience)
			})
		);
		// A trace goes in front of the first entry that is not newer than it: the API's order holds.
		for (const t of traces) {
			const at = out.findIndex((r) => r.day <= t.day);
			out.splice(at < 0 ? out.length : at, 0, { id: t.id, entry: false, day: t.day, recorded: false, text: t.text });
		}
		return out;
	});
	const badge = $derived(audience === 'client' ? 'Added by the studio' : 'Recorded for the client');
</script>

{#if rows.length}
	<ol class="history">
		{#each rows as row (row.id)}
			<li id={row.entry ? `entry-${row.id}` : undefined}>
				<time datetime={row.day}>{dayText(row.day)}</time>
				<div class="what">
					<p class="line">
						{#if projects[row.id]}<a class="project" href={projects[row.id].href}>{projects[row.id].name}</a>{': '}{/if}{row.text}
						{#if row.recorded}
							<span class="badge">{badge}</span>
						{/if}
					</p>
					{#if row.detail}
						<p class="detail muted">{row.detail}</p>
					{/if}
					{#if row.recorded && correctionLink && audience === 'studio'}
						<p class="detail"><a class="tap" href={CORRECTION_HELP} data-testid="history-correct-link">Recorded by mistake? How to correct it</a></p>
					{/if}
				</div>
			</li>
		{/each}
	</ol>
{:else}
	<EmptyState line="Nothing has been decided yet." />
{/if}

<style>
	.history {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	li {
		display: grid;
		grid-template-columns: 6rem minmax(0, 1fr);
		gap: var(--space-3);
		overflow-wrap: anywhere;
		/* A deep link (#entry-{id}) lands clear of the header. */
		scroll-margin-top: 5rem;
	}
	time {
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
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
	.badge {
		display: inline-block;
		margin-left: var(--space-2);
		padding: 0 var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		font-size: 0.85em;
		font-weight: 600;
		color: var(--text-strong);
	}
</style>
