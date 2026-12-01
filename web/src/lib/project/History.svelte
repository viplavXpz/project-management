<script lang="ts">
	/**
	 * The project's history for one audience (Plan 3B D10): newest first, the day first, the
	 * sentence, the note or reason, and a text badge on decisions the studio recorded for the
	 * client (never colour alone).
	 */
	import { CORRECTION_HELP } from '$lib/help/links';
	import { dayText, historyLine } from './history';
	import type { HistoryEntryClient, HistoryEntryStudio, HistoryTrace } from './types';

	let {
		entries,
		audience,
		traces = [],
		correctionLink = false
	}: {
		entries: (HistoryEntryClient | HistoryEntryStudio)[];
		audience: 'client' | 'studio';
		traces?: HistoryTrace[];
		/** Under each recorded entry, link the correction document (gate P-1; studio readers who
		 *  may open it). */
		correctionLink?: boolean;
	} = $props();

	const rows = $derived.by(() => {
		const out: { id: string; day: string; recorded: boolean; text: string; detail?: string }[] = entries.map(
			(entry) => ({
				id: entry.id,
				day: entry.happened_on,
				recorded: !!entry.on_behalf,
				...historyLine(entry, audience)
			})
		);
		// A trace goes in front of the first entry that is not newer than it: the API's order holds.
		for (const t of traces) {
			const at = out.findIndex((r) => r.day <= t.day);
			out.splice(at < 0 ? out.length : at, 0, { id: t.id, day: t.day, recorded: false, text: t.text });
		}
		return out;
	});
	const badge = $derived(audience === 'client' ? 'On your behalf' : 'Recorded for the client');
</script>

{#if rows.length}
	<ol class="history">
		{#each rows as row (row.id)}
			<li>
				<time datetime={row.day}>{dayText(row.day)}</time>
				<div class="what">
					<p class="line">
						{row.text}
						{#if row.recorded}
							<span class="badge">{badge}</span>
						{/if}
					</p>
					{#if row.detail}
						<p class="detail muted">{row.detail}</p>
					{/if}
					{#if row.recorded && correctionLink && audience === 'studio'}
						<p class="detail"><a href={CORRECTION_HELP} data-testid="history-correct-link">Recorded by mistake? How to correct it</a></p>
					{/if}
				</div>
			</li>
		{/each}
	</ol>
{:else}
	<p class="muted">Nothing has been decided yet.</p>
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
	}
	time {
		color: var(--text-muted, inherit);
		font-variant-numeric: tabular-nums;
	}
	.line,
	.detail {
		margin: 0;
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
		border-radius: var(--radius-pill, 999px);
		font-size: 0.85em;
		font-weight: 600;
		color: var(--text-strong);
	}
</style>
