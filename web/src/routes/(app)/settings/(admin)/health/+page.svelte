<script lang="ts">
	import { tick } from 'svelte';
	import { afterNavigate } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
	import { setHealthDot } from '$lib/admin/health-dot.svelte';
	import { faults, healthProblems, jobSentence, verdict, type Problem } from '$lib/admin/health';
	import { splitJobError, jobKindLabel } from '$lib/project/files';
	import {
		bounceSentence,
		channelLabel,
		complaintSentence,
		eventLabel,
		limitSentence,
		queueSentence,
		templatesSentence,
		unreachableReasons,
		whatsappSentence
	} from '$lib/admin/notify-text';
	import {
		archiveSentence,
		backupSentence,
		bytesText,
		checkLabel,
		checkSentence,
		diskLabel,
		testAlertSentence,
		watchdogSentence
	} from '$lib/admin/system-text';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	const mutator = provideMutator();
	let message = $state('');
	let details = $state(false);

	// Health's parts had their own addresses (`/settings/health/jobs|notifications|system`, ruling
	// R3): they land here with the part as the fragment, so the details open at that section (or
	// the page top when the part has nothing to show).
	const PARTS = ['jobs', 'notifications', 'system'];
	afterNavigate(async ({ to }) => {
		const part = to?.url.hash.slice(1) ?? '';
		if (!PARTS.includes(part)) return;
		details = true;
		await tick();
		document.getElementById(part)?.scrollIntoView({ block: 'start' });
	});

	const s = $derived(data.system);
	const n = $derived(data.notify);
	const problems = $derived(healthProblems({ system: s, jobs: data.jobs, notify: n }));
	// The page and the dot on the initials say the same number of faults: the page is the fresh read.
	$effect(() => {
		if (s) setHealthDot(faults(problems));
	});

	async function replay(job: (typeof data.jobs)[number]) {
		const ok = await confirmAction({
			title: `Run "${jobKindLabel(job.kind)}" again?`,
			body: 'It goes back to the queue with its attempts reset. Do this only after the cause is fixed (a missing tool, a full disk), or it fails again.',
			confirmLabel: 'Try again'
		});
		if (!ok) return;
		message = '';
		const result = await mutator.run(() => api(fetch, `/api/admin/jobs/${encodeURIComponent(job.id)}/replay`, { method: 'POST' }), {
			done: 'Queued again'
		});
		message = messageOf(result, { confirmed: true });
	}

	async function resume() {
		const ok = await confirmAction({
			title: 'Resume notification email?',
			body: 'Emails start going out again. Check first that the addresses which bounced are fixed: more bounces pause it again.',
			confirmLabel: 'Resume email'
		});
		if (!ok) return;
		message = '';
		const result = await mutator.run(() => api(fetch, '/api/admin/notify/email/resume', { method: 'POST' }), {
			done: 'Notification email resumed'
		});
		message = messageOf(result, { confirmed: true });
	}

	async function sendTest() {
		message = '';
		const result = await mutator.run(() => api(fetch, '/api/admin/system/test-alert', { method: 'POST' }), {
			done: 'Test alert sent. Every Admin should get it by email and WhatsApp within a minute or two.'
		});
		message = messageOf(result, { confirmed: true });
	}

	function actionOf(p: Problem) {
		if (!p.action || !data.canAct) return null;
		const a = p.action;
		return a.kind === 'resume'
			? { label: 'Resume email', name: `Resume email: ${p.title}`, onclick: resume, busy: mutator.busy, testid: 'resume-email' }
			: {
					label: 'Try again',
					name: `Try again: ${p.title}`,
					onclick: () => void replay(a.job),
					busy: mutator.busy,
					testid: 'replay-job'
				};
	}
</script>

<svelte:head>
	<title>System health · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="System health">
	{#snippet meta()}<span data-testid="health-verdict">{verdict(problems.length, problems.length - faults(problems))}</span>{#if problems.length === 0 && s}. Checked {s.checks.length > 0 ? formatInstant(s.checks[0].checked_at) : 'just now'}.{/if}{/snippet}
</PageHeader>

<FormMessage {message} />

{#if problems.length > 0}
	<List label="What is wrong" hideLabel count={problems.length} testid="problems">
		{#each problems as p (p.id)}
			<ListRow name={p.title} detail={p.sentence} action={actionOf(p) ?? null} testid="problem-row" />
		{/each}
	</List>
{/if}

<div class="more">
	<button type="button" class="btn quiet" aria-expanded={details} aria-controls="health-details" onclick={() => (details = !details)}>
		{details ? 'Hide details' : 'Details'}
	</button>
</div>

{#if details}
	<div id="health-details" class="details" data-testid="health-details">
		{#if s}
			<section id="system" aria-labelledby="h-checks">
				<h2 id="h-checks" class="label">What the watchdog checks every minute</h2>
				<p data-testid="watchdog" class:warn={!s.watchdog.alive} role={s.watchdog.alive ? undefined : 'alert'}>
					{watchdogSentence(s.watchdog)}
				</p>
				{#if s.checks.length === 0}
					<p class="muted" data-testid="checks-none">Nothing has been checked yet.</p>
				{:else}
					<ul class="plain" data-testid="checks-table">
						{#each s.checks as c (c.kind)}
							<li data-check={c.kind} data-ok={c.ok}>
								<strong>{checkLabel(c.kind)}</strong>
								<span class:warn={!c.ok}>{checkSentence(c)}</span>
							</li>
						{/each}
					</ul>
				{/if}
			</section>

			<section aria-labelledby="h-disks">
				<h2 id="h-disks" class="label">Disk space</h2>
				{#if s.disks.length === 0}
					<p class="muted" data-testid="disks-none">No disk readings yet.</p>
				{:else}
					<ul class="plain" data-testid="disks-list">
						{#each s.disks as d (d.name)}
							<li data-disk={d.name}>
								<strong>{diskLabel(d.name)}</strong>
								{bytesText(d.free_bytes)} free of {bytesText(d.total_bytes)} ({d.free_percent}% free)
							</li>
						{/each}
					</ul>
				{/if}
			</section>

			<section aria-labelledby="h-backups">
				<h2 id="h-backups" class="label">Backups</h2>
				<ul class="plain" data-testid="backups-list">
					{#each s.backups as b (b.kind)}
						<li data-backup={b.kind} class:warn={b.last_ok === false}>{backupSentence(b)}</li>
					{/each}
				</ul>
				{#if archiveSentence(s.archive)}
					<p data-testid="archive">{archiveSentence(s.archive)}</p>
				{/if}
			</section>

			{#if data.jobs.length > 0}
				<section id="jobs" aria-labelledby="h-jobs">
					<h2 id="h-jobs" class="label">Stopped background jobs</h2>
					<ul class="plain" data-testid="jobs-details">
						{#each data.jobs as job (job.id)}
							{@const err = splitJobError(job.last_error)}
							{@const file = (job.payload as { file_id?: unknown } | null)?.file_id}
							<li data-testid="job-row">
								<strong>{jobKindLabel(job.kind)}</strong>
								<span data-testid="job-state">{jobSentence(job)}</span>
								<span class="muted">
									Attempts {job.attempts} of {job.max_attempts}. Error {err.code ?? 'none recorded'}. Changed {formatInstant(job.updated_at)}.{#if typeof file === 'string'} File <code>{file}</code>.{/if}
								</span>
								{#if err.detail}<code class="block">{err.detail}</code>{/if}
							</li>
						{/each}
					</ul>
				</section>
			{/if}
		{/if}

		{#if n}
			<section id="notifications" aria-labelledby="h-messages">
				<h2 id="h-messages" class="label">Messages</h2>
				{#if !n.email.live}
					<p class="muted" data-testid="email-off">Notification email is switched off in the server settings.</p>
				{/if}
				<p data-testid="bounce-sentence">{bounceSentence(n.email)}</p>
				{#if complaintSentence(n.email)}<p>{complaintSentence(n.email)}</p>{/if}
				<p class="muted">{limitSentence(n.email)}</p>
				{#if !n.whatsapp.live}
					<p class="muted" data-testid="whatsapp-off">WhatsApp notifications are switched off in the server settings.</p>
				{/if}
				<p data-testid="whatsapp-use">{whatsappSentence(n.whatsapp)}</p>
				<p class="muted">{templatesSentence(n.whatsapp)}</p>
				<p data-testid="queue-sentence">{queueSentence(n.queue)}</p>
				{#if n.failed_7d.length === 0}
					<p data-testid="failed-none">No message failed in the last 7 days.</p>
				{:else}
					<ul class="plain" data-testid="failed-table">
						{#each n.failed_7d as f (f.event + f.channel)}
							<li>{f.count} failed: {eventLabel(f.event)}, by {channelLabel(f.channel)}</li>
						{/each}
					</ul>
				{/if}
				{#if n.people}
					{#if n.people.length === 0}
						<p data-testid="people-none">Everyone can be reached.</p>
					{:else}
						<ul class="plain" data-testid="people-list">
							{#each n.people as p (p.user_id)}
								<li>
									<strong>{p.name}</strong>
									{#each unreachableReasons(p) as reason (reason)}<span>{reason}</span>{/each}
								</li>
							{/each}
						</ul>
					{/if}
				{/if}
			</section>
		{/if}

		{#if s || n}
			{@const alerts = s?.recent_alerts ?? n?.recent_alerts ?? []}
			<section aria-labelledby="h-alerts">
				<h2 id="h-alerts" class="label">Recent alerts</h2>
				{#if alerts.length === 0}
					<p data-testid="alerts-none">No alerts lately.</p>
				{:else}
					<ul class="plain" data-testid="alerts-list">
						{#each alerts as a, i (i)}
							<li>
								<strong>{a.title}</strong>
								<span class="muted">{formatInstant(a.at)}</span>
								{#if a.detail}<span>{a.detail}</span>{/if}
							</li>
						{/each}
					</ul>
				{/if}
				<p class="muted">Alerts go to every Admin by email and WhatsApp. They cannot be muted.</p>
			</section>
		{/if}

		{#if s}
			<section aria-labelledby="h-test">
				<h2 id="h-test" class="label">Check that alerts reach you</h2>
				{#if data.canAct}
					<p>
						<button type="button" class="btn quiet" aria-disabled={mutator.busy || s.test_alerts_left <= 0 ? 'true' : undefined} onclick={() => s.test_alerts_left > 0 && sendTest()}>
							Send a test alert
						</button>
					</p>
					<p class="muted" data-testid="test-left">{testAlertSentence(s.test_alerts_left)}</p>
				{:else}
					<p class="muted">Not available while you are viewing the portal as someone else.</p>
				{/if}
			</section>
		{/if}
	</div>
{/if}

{#if !s && !n}
	<EmptyState line="Nothing to show." />
{/if}

<style>
	.more {
		margin-top: var(--space-5);
	}
	.details {
		display: grid;
		gap: var(--space-6);
		margin-top: var(--space-4);
		max-width: var(--read);
	}
	/* A part opened by its old address stops below the phone's top strip. */
	.details > section {
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	section p {
		margin: 0 0 var(--space-2);
	}
	.plain {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.plain li {
		display: grid;
		gap: 2px;
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.plain strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.warn {
		color: var(--danger);
	}
	.block {
		display: block;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
