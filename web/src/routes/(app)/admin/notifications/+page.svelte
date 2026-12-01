<script lang="ts">
	import { api } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
	import {
		bounceSentence,
		channelLabel,
		complaintSentence,
		eventLabel,
		limitSentence,
		queueSentence,
		type Queue,
		templatesSentence,
		unreachableReasons,
		whatsappSentence
	} from '$lib/admin/notify-text';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	const mutator = provideMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let message = $state('');
	// Fields the API may add (the notifier's fix round); the page reads them when present.
	interface RecentAlert {
		title: string;
		at: string;
		detail?: string | null;
	}
	const o = $derived(data.overview as typeof data.overview & { queue?: Queue; recent_alerts?: RecentAlert[] });

	async function resume() {
		message = '';
		const ok = await confirmAction({
			title: 'Resume notification email?',
			body: 'Notification emails start going out again. Check first that the addresses which bounced have been fixed: more bounces can pause email again.',
			confirmLabel: 'Resume notification email'
		});
		if (!ok) return;
		const result = await mutator.run(() => api(fetch, '/api/admin/notify/email/resume', { method: 'POST' }), {
			done: 'Notification email resumed.'
		});
		message = messageOf(result, { confirmed: true });
	}
</script>

<svelte:head>
	<title>Notifications · Admin · Xperienz</title>
</svelte:head>

<h1>Notifications</h1>

{#if o.email.paused}
	<section class="card banner" role="alert" aria-labelledby="paused-title" data-testid="email-paused">
		<h2 id="paused-title" data-focus-title>Notification email is paused</h2>
		<p>
			Paused since {formatInstant(o.email.paused.since)}.
			{#if o.email.paused.reason}{o.email.paused.reason}.{/if}
			Sign-in codes are not affected. People still get in-app notices and WhatsApp messages.
		</p>
		{#if data.canResume}
			<button class="btn" type="button" aria-disabled={busy} onclick={resume}>Resume notification email</button>
		{:else}
			<p class="muted">An Admin with permission to manage settings can resume it.</p>
		{/if}
		<FormMessage {message} />
	</section>
{/if}

<section class="card" aria-labelledby="email-title">
	<h2 id="email-title">Email</h2>
	{#if !o.email.live}
		<p class="muted" data-testid="email-off">Notification email is switched off in the server settings.</p>
	{/if}
	<p data-testid="bounce-sentence">{bounceSentence(o.email)}</p>
	{#if complaintSentence(o.email)}
		<p>{complaintSentence(o.email)}</p>
	{/if}
	<p class="muted">{limitSentence(o.email)}</p>
</section>

<section class="card" aria-labelledby="wa-title">
	<h2 id="wa-title">WhatsApp</h2>
	{#if !o.whatsapp.live}
		<p class="muted" data-testid="whatsapp-off">WhatsApp notifications are switched off in the server settings.</p>
	{/if}
	<p data-testid="whatsapp-use">{whatsappSentence(o.whatsapp)}</p>
	<p class="muted">{templatesSentence(o.whatsapp)}</p>
</section>

{#if o.queue}
	<section class="card" aria-labelledby="queue-title">
		<h2 id="queue-title">Waiting to be sent</h2>
		<p data-testid="queue-sentence">{queueSentence(o.queue)}</p>
	</section>
{/if}

<section class="card" aria-labelledby="failed-title">
	<h2 id="failed-title">Messages that failed in the last 7 days</h2>
	{#if o.failed_7d.length === 0}
		<p data-testid="failed-none">None.</p>
	{:else}
		<table data-testid="failed-table">
			<thead>
				<tr><th scope="col">What it was about</th><th scope="col">Channel</th><th scope="col">Failed</th></tr>
			</thead>
			<tbody>
				{#each o.failed_7d as f (f.event + f.channel)}
					<tr><td>{eventLabel(f.event)}</td><td>{channelLabel(f.channel)}</td><td>{f.count}</td></tr>
				{/each}
			</tbody>
		</table>
	{/if}
</section>

{#if o.recent_alerts}
	<section class="card" aria-labelledby="alerts-title">
		<h2 id="alerts-title">Recent alerts</h2>
		{#if o.recent_alerts.length === 0}
			<p data-testid="alerts-none">No alerts lately.</p>
		{:else}
			<ul class="alerts" data-testid="alerts-list">
				{#each o.recent_alerts as a (a.at + a.title)}
					<li>
						<strong>{a.title}</strong>
						<span class="muted">{formatInstant(a.at)}</span>
						{#if a.detail}<span class="detail">{a.detail}</span>{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}

{#if o.people}
	<section class="card" aria-labelledby="people-title">
		<h2 id="people-title">People we cannot reach</h2>
		{#if o.people.length === 0}
			<p data-testid="people-none">Everyone can be reached.</p>
		{:else}
			<ul class="people" data-testid="people-list">
				{#each o.people as p (p.user_id)}
					<li>
						<strong>{p.name}</strong>
						<ul>
							{#each unreachableReasons(p) as reason (reason)}
								<li>{reason}</li>
							{/each}
						</ul>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}

<style>
	section {
		margin-bottom: var(--space-4);
		max-width: 60rem;
	}
	.banner {
		border-color: var(--danger);
	}
	table {
		border-collapse: collapse;
		width: 100%;
	}
	th,
	td {
		text-align: left;
		padding: var(--space-2) var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.alerts {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.alerts li {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.alerts .detail {
		display: block;
	}
	.people,
	.people ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.people > li {
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
</style>
