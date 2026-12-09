<script lang="ts">
	/** An import's progress and result, with "See the people" and Undo. */
	import { invalidateAll } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { refusal, undoImport } from './api';
	import { n, percent, resultLines, undoText } from './counts';
	import type { ImportView } from './types';

	let { job }: { job: ImportView } = $props();

	let message = $state('');
	let busy = $state(false);

	const pct = $derived(percent(job.done, job.total));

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
		<p class="line">Finished: {n(job.total)} rows read.</p>
	{:else if job.state === 'undone'}
		<p class="line">This import was undone.</p>
	{:else}
		<p class="line err">{job.error ?? 'This import could not be finished.'}</p>
	{/if}

	<ul class="results" data-testid="import-results">
		{#each resultLines(job) as line (line)}<li>{line}</li>{/each}
	</ul>

	<FormMessage {message} />
	<div class="actions">
		{#if job.created + job.merged > 0 && job.state !== 'undone'}
			<a class="btn quiet" href="#import-people" data-testid="see-people">See the people</a>
		{/if}
		{#if job.state === 'done' && job.undo && job.undo.removable + job.undo.kept > 0}
			<button type="button" class="btn quiet" aria-disabled={busy ? 'true' : undefined} onclick={undo} data-testid="undo-import">
				Undo import
			</button>
		{/if}
	</div>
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
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
