<script lang="ts">
	import { api } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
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
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	const mutator = provideMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let message = $state('');
	const s = $derived(data.system);
	const problems = $derived(s.checks.filter((c) => !c.ok));

	async function sendTest() {
		message = '';
		const result = await mutator.run(
			() => api(fetch, '/api/admin/system/test-alert', { method: 'POST' }),
			{
				done: 'Test alert sent. Every Admin should get it by email and WhatsApp within a minute or two.'
			}
		);
		message = messageOf(result, { confirmed: true });
	}
</script>

<svelte:head>
	<title>System · Admin · Xperienz</title>
</svelte:head>

<h1>System</h1>

<p data-testid="watchdog" class:warn={!s.watchdog.alive} role={s.watchdog.alive ? undefined : 'alert'}>
	{watchdogSentence(s.watchdog)}
</p>

{#if problems.length > 0}
	<section class="card banner" aria-labelledby="problems-title" data-testid="problems">
		<h2 id="problems-title">{problems.length === 1 ? '1 problem' : `${problems.length} problems`}</h2>
		<ul>
			{#each problems as c (c.kind)}
				<li><strong>{checkLabel(c.kind)}</strong>: {c.detail || 'not working'}</li>
			{/each}
		</ul>
	</section>
{/if}

<section class="card" aria-labelledby="checks-title">
	<h2 id="checks-title">What the watchdog checks every minute</h2>
	{#if s.checks.length === 0}
		<p class="muted" data-testid="checks-none">Nothing has been checked yet.</p>
	{:else}
		<table data-testid="checks-table">
			<thead>
				<tr><th scope="col">Check</th><th scope="col">Result</th><th scope="col">Last checked</th></tr>
			</thead>
			<tbody>
				{#each s.checks as c (c.kind)}
					<tr data-check={c.kind} data-ok={c.ok}>
						<th scope="row">{checkLabel(c.kind)}</th>
						<td class:warn={!c.ok}>{checkSentence(c)}</td>
						<td>{formatInstant(c.checked_at)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</section>

<section class="card" aria-labelledby="disks-title">
	<h2 id="disks-title">Disk space</h2>
	{#if s.disks.length === 0}
		<p class="muted" data-testid="disks-none">No disk readings yet.</p>
	{:else}
		<ul class="plain" data-testid="disks-list">
			{#each s.disks as d (d.name)}
				<li data-disk={d.name}>
					<strong>{diskLabel(d.name)}</strong>:
					{bytesText(d.free_bytes)} free of {bytesText(d.total_bytes)} ({d.free_percent}% free)
					<span class="muted">read {formatInstant(d.at)}</span>
				</li>
			{/each}
		</ul>
	{/if}
	<p class="muted">An alert goes out below 15% free (or 10 GiB on a large disk), and a louder one below 5%.</p>
</section>

<section class="card" aria-labelledby="backups-title">
	<h2 id="backups-title">Backups</h2>
	<ul class="plain" data-testid="backups-list">
		{#each s.backups as b (b.kind)}
			<li data-backup={b.kind} class:warn={b.last_ok === false}>{backupSentence(b)}</li>
		{/each}
	</ul>
	{#if archiveSentence(s.archive)}
		<p data-testid="archive">{archiveSentence(s.archive)}</p>
	{/if}
</section>

<section class="card" aria-labelledby="alerts-title">
	<h2 id="alerts-title">Recent alerts</h2>
	{#if s.recent_alerts.length === 0}
		<p data-testid="alerts-none">No alerts lately.</p>
	{:else}
		<ul class="alerts" data-testid="alerts-list">
			{#each s.recent_alerts as a, i (i)}
				<li>
					<strong>{a.title}</strong>
					<span class="muted">{formatInstant(a.at)}</span>
					{#if a.detail}<span class="detail">{a.detail}</span>{/if}
				</li>
			{/each}
		</ul>
	{/if}
	<p class="muted">Alerts go to every Admin at once, by email and WhatsApp. They cannot be muted. <a href="/admin/notifications">Delivery status</a></p>
</section>

<section class="card" aria-labelledby="test-title">
	<h2 id="test-title">Check that alerts reach you</h2>
	<p>Sends a harmless test alert to every Admin. If you do not get it, tell whoever runs the server.</p>
	{#if data.canTest}
		<button class="btn" type="button" aria-disabled={busy ?? (s.test_alerts_left <= 0 ? 'true' : undefined)} onclick={() => s.test_alerts_left > 0 && sendTest()}>
			Send a test alert
		</button>
		<p class="muted" data-testid="test-left">{testAlertSentence(s.test_alerts_left)}</p>
		<FormMessage {message} />
	{:else}
		<p class="muted">Not available while you are viewing the portal as someone else.</p>
	{/if}
</section>

<style>
	section {
		margin-bottom: var(--space-4);
		max-width: 60rem;
	}
	.banner {
		border-color: var(--danger);
	}
	.warn {
		color: var(--danger);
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
	.plain,
	.alerts {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.plain li,
	.alerts li {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.alerts .detail {
		display: block;
	}
</style>
