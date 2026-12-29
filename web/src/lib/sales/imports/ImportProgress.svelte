<script lang="ts">
	/** An import's progress and result, with "See the people" and Undo. */
	import { invalidateAll } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { WARNING } from '$lib/ui/icons';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { refusal, undoImport } from './api';
	import { marketLabel } from '../market';
	import { finishedLine, misfitLine, misfitsLink, n, percent, resultLines, undoLabel, undoText, undoWhy } from './counts';
	import type { ImportView } from './types';

	let { job }: { job: ImportView } = $props();

	let message = $state('');
	let busy = $state(false);

	const pct = $derived(percent(job.done, job.total));
	// Finished with nobody added (UI audit 23 Dec): one warning that says why, "Try another file" as
	// the main button, and no zero tiles, zero lines or Undo with nothing to undo.
	const nobody = $derived(job.state === 'done' && job.created === 0);
	const tiles = $derived(
		[
			{ label: 'Added', value: job.created },
			{ label: 'Already here', value: job.merged },
			{ label: 'Need a decision', value: job.review_open }
		].filter((t) => !nobody || t.value > 0)
	);
	// Rows waiting for a decision: the tile and the review queue's heading under it say how many, so
	// the result lines and the summary do not say it again (round 7, 6.6: the count four times).
	const queued = $derived(job.state === 'done' && job.review_open > 0);
	const lines = $derived(resultLines(job).filter((l) => (!nobody || !l.startsWith('0 ')) && !(queued && l.endsWith(' waiting for you'))));
	const summary = $derived((job.summary ?? []).filter((l) => !(queued && / waiting for your decision\b/.test(l))));

	async function undo() {
		if (busy || !job.undo) return;
		const ok = await confirmAction({
			title: 'Undo this import?',
			body: undoText(job.undo.removable, job.undo.kept),
			confirmLabel: 'Undo import',
			danger: true
		});
		if (!ok) return;
		busy = true;
		message = '';
		try {
			const res = await undoImport(fetch, job.id);
			if (res.ok) {
				const r = (await res.json()) as { removed: number; kept: number };
				toast(`Removed ${n(r.removed)} ${r.removed === 1 ? 'person' : 'people'}. ${n(r.kept)} stayed.`);
				await invalidateAll();
			} else {
				message = await refusal(res);
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<section class="progress" aria-labelledby="progress-h" data-testid="import-progress" data-state={job.state}>
	<h2 id="progress-h" class="sr-only">Progress</h2>
	{#if job.state === 'running'}
		<p class="line" aria-live="polite">
			Adding people: {n(job.done)} of {n(job.total)} rows
		</p>
		<progress max="100" value={pct} aria-label="Import progress">{pct}%</progress>
	{:else if job.state === 'done'}
		{#if nobody}
			<p class="line warn" data-testid="import-finished"><Icon path={WARNING} size={18} /><span>{finishedLine(job)}</span></p>
		{:else}
			<p class="line" data-testid="import-finished">{finishedLine(job)}</p>
		{/if}
	{:else if job.state === 'undone'}
		<p class="line">This import was undone.</p>
	{:else}
		<p class="line err">{job.error ?? 'This import could not be finished.'}</p>
	{/if}

	{#if job.market}
		<p class="market" data-testid="import-market">Market: {marketLabel(job.market)}</p>
		{#if (job.market_misfits ?? 0) > 0}
			<p class="market" data-testid="import-misfits">{misfitLine(job.market_misfits ?? 0, job.market)} <a href={misfitsLink(job.list_id).href} data-testid="import-misfits-link">{misfitsLink(job.list_id).label}</a></p>
		{/if}
	{/if}

	<!-- The three numbers that matter, large. -->
	{#if tiles.length}
		<dl class="tiles" data-testid="import-tiles">
			{#each tiles as t (t.label)}<div class="tile"><dt>{t.label}</dt><dd>{n(t.value)}</dd></div>{/each}
		</dl>
	{/if}

	{#if lines.length}
		<ul class="results" data-testid="import-results">
			{#each lines as line (line)}<li>{line}</li>{/each}
		</ul>
	{/if}
	{#if summary.length}
		<!-- What happened to the rows and why, in plain sentences (how each was matched). -->
		<ul class="results summary" data-testid="import-summary">
			{#each summary as line (line)}<li>{line}</li>{/each}
		</ul>
	{/if}

	<FormMessage {message} />
	<div class="actions">
		{#if job.created + job.merged > 0 && job.state !== 'undone'}
			<a class="btn quiet" href="#import-people" data-testid="see-people">See the people</a>
		{/if}
		{#if (job.state === 'done' || job.state === 'failed') && job.undo && job.undo.removable > 0}
			<button type="button" class="btn quiet" aria-disabled={busy ? 'true' : undefined} onclick={undo} data-testid="undo-import">
				{undoLabel(job.undo.removable)}
			</button>
		{:else if undoWhy(job) && job.state !== 'undone' && !nobody}
			<button type="button" class="btn quiet" aria-disabled="true" aria-describedby="undo-why" data-testid="undo-import-off">Undo this import</button>
		{/if}
		{#if nobody}
			<!-- The main button while nothing else is left to do; with rows to decide, the queue's own
			     button is (round 7, 6.6: two orange buttons). -->
			<a class={queued ? 'btn quiet' : 'btn'} href="/sales/imports?new=1" data-testid="try-another">Try another file</a>
		{/if}
	</div>
	{#if undoWhy(job) && job.state !== 'undone' && !nobody}<p class="why" id="undo-why" data-testid="undo-why">{undoWhy(job)}</p>{/if}
</section>

<style>
	.progress {
		display: grid;
		gap: var(--space-3);
		margin-bottom: var(--space-6);
	}
	.line {
		margin: 0;
		font-weight: 600;
	}
	.warn {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		color: var(--warning);
	}
	.warn :global(svg) {
		flex: none;
		margin-top: 2px;
	}
	.market {
		margin: 0;
	}
	.err {
		color: var(--danger);
	}
	progress {
		width: 100%;
		max-width: 28rem;
	}
	.results {
		margin: 0;
		padding-left: var(--space-5);
		color: var(--text-2);
	}
	.tiles {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin: 0;
	}
	.tile {
		min-width: 8rem;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.tile dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	.tile dd {
		margin: 0;
		font: var(--t-title, var(--t-strong));
		font-size: 1.5rem;
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
	}
	.why {
		margin: 0;
		color: var(--text-2);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
