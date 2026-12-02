<script lang="ts">
	import { api } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
	import { jobKindLabel, splitJobError } from '$lib/project/files';
	import { failureSentence } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import type { JobView } from '$lib/media/types';

	let { data } = $props();

	const mutator = provideMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});

	function fileOf(job: JobView): string | null {
		const p = job.payload as { file_id?: unknown } | null;
		return typeof p?.file_id === 'string' ? p.file_id : null;
	}

	/** What a job's status means, in words (QA3-5). A failure of the file itself says what to do (MEDIA-14). */
	function statusSentence(job: JobView): string {
		const status = job.status;
		if (job.file_fault)
			return `The file could not be processed, and trying again would fail the same way. ${failureSentence(splitJobError(job.last_error).code)}`;
		if (status === 'dead') return 'Stopped: it failed on every attempt. It will not run again unless you replay it.';
		if (status === 'failed') return 'Stopped for good: trying again would not fix it. Replay it once the cause is fixed.';
		if (status === 'queued') return 'Waiting in the queue to run again.';
		return status;
	}

	async function replay(job: JobView) {
		messages[job.id] = '';
		const ok = await confirmAction({
			title: `Run "${jobKindLabel(job.kind)}" again?`,
			body: 'The job goes back to the queue with its attempts reset. Replay only after fixing what made it fail (for example a missing tool or a full disk), or it will fail again.',
			confirmLabel: 'Replay job'
		});
		if (!ok) return;
		const result = await mutator.run(() => api(fetch, `/api/admin/jobs/${encodeURIComponent(job.id)}/replay`, { method: 'POST' }), {
			done: 'Job queued again.'
		});
		messages[job.id] = messageOf(result, { confirmed: true });
	}
</script>

<svelte:head>
	<title>Jobs · Admin · Xperienz</title>
</svelte:head>

<h1>Background jobs</h1>
<p class="muted intro">
	Media processing that stopped. Neither kind runs again on its own: <strong>failed</strong> jobs hit a problem that
	trying again would not fix (for example a damaged file), and <strong>dead</strong> jobs failed on every one of their
	attempts. Replay sends a job back to the queue once the cause is fixed.
</p>

{#if data.jobs.length === 0}
	<p class="card" data-testid="jobs-empty">No failed or dead jobs. Everything has been processed.</p>
{:else}
	<ul class="jobs" aria-label="Failed and dead jobs">
		{#each data.jobs as job (job.id)}
			{@const err = splitJobError(job.last_error)}
			{@const file = fileOf(job)}
			<li class="card job" data-testid="job-row">
				<h2 class="title" data-focus-title>
					{jobKindLabel(job.kind)}
					<span class="badge" class:dead={job.status === 'dead'}
						>{job.status === 'dead' ? 'Dead (system)' : job.file_fault ? 'File problem' : 'Failed'}</span
					>
				</h2>
				<p class="state" data-testid="job-state">{statusSentence(job)}</p>
				<dl class="facts">
					{#if file}
						<div><dt>File</dt><dd><code>{file}</code></dd></div>
					{/if}
					<div><dt>Attempts</dt><dd>{job.attempts} of {job.max_attempts}</dd></div>
					<div><dt>Error code</dt><dd>{err.code ?? 'None recorded'}</dd></div>
					<div><dt>Last changed</dt><dd>{formatInstant(job.updated_at)}</dd></div>
					<!-- QA3-5: a next try only exists while a job waits in the queue; failed and dead jobs
					     never run again on their own. -->
					{#if job.status === 'queued' && Date.parse(job.run_after) > Date.parse(job.updated_at)}
						<div><dt>Next try</dt><dd>{formatInstant(job.run_after)}</dd></div>
					{/if}
				</dl>
				{#if err.detail}
					<details>
						<summary>Last error text</summary>
						<pre class="error">{err.detail}</pre>
					</details>
				{/if}
				{#if !data.previewing && !job.file_fault}
					<div class="actions">
						<button class="btn secondary small" type="button" aria-disabled={busy} onclick={() => replay(job)}>
							Replay <span class="sr-only">{jobKindLabel(job.kind)} job</span>
						</button>
					</div>
				{/if}
				<FormMessage message={messages[job.id] ?? ''} />
			</li>
		{/each}
	</ul>
{/if}

<style>
	.intro {
		max-width: 70ch;
		margin: 0 0 var(--space-5);
	}
	.jobs {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-4);
	}
	.title {
		font-size: 1.05rem;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.badge {
		font-size: 0.8rem;
		padding: 2px var(--space-2);
		border: 1px solid var(--warning);
		color: var(--warning);
		border-radius: 999px;
	}
	.badge.dead {
		border-color: var(--danger);
		color: var(--danger);
	}
	.state {
		margin: 0 0 var(--space-3);
	}
	.facts {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
		gap: var(--space-2) var(--space-4);
		margin: 0 0 var(--space-3);
	}
	.facts div {
		min-width: 0;
	}
	.facts dt {
		color: var(--text-2);
		font-size: 0.85rem;
	}
	.facts dd {
		margin: 0;
	}
	code {
		overflow-wrap: anywhere;
	}
	.error {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		background: var(--surface-2);
		padding: var(--space-3);
		border-radius: var(--radius-input);
		max-height: 16rem;
		overflow: auto;
	}
	summary {
		cursor: pointer;
		padding: var(--space-3) 0;
	}
	.actions {
		margin-top: var(--space-3);
	}
</style>
