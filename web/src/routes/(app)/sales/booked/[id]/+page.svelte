<script lang="ts">
	// A lead the rep booked, now with someone else: everything to read, nothing to press.
	import BackLink from '$lib/ui/BackLink.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { currentZone, dayAt } from '$lib/format';
	import { entryLabel, entryLine, shortWhen } from '$lib/sales/people/timeline-words';
	import { groupNumber } from '$lib/sales/people/brief';

	let { data } = $props();
	const person = $derived(data.person);
	const facts = $derived(
		[
			['Status', person.status_label],
			['Meeting', person.meeting_at ? dayAt(person.meeting_at, currentZone()) : null],
			['Meeting notes', person.meeting_remarks],
			['Company', person.company_name],
			['Job title', person.job_title],
			// Grouped as on the lead page and the call card, "+91 98765 00001" (round 4, ui no. 14).
			['Phone', person.phones.map((p) => groupNumber(p.e164)).join(', ')],
			['Email', person.email],
			['LinkedIn', person.linkedin_url],
			['Location', person.location],
			['Last note', person.last_note?.text]
		].filter((f): f is [string, string] => !!f[1])
	);
</script>

<svelte:head><title>{person.name} · Sales</title></svelte:head>

<BackLink parent={{ label: 'Leads', href: '/sales/people?booked_by_me=true' }} />
<PageHeader title={person.name} meta="You booked this lead. You can read it, not change or call it." />

<dl data-testid="booked-lead">
	{#each facts as [label, value] (label)}
		<dt>{label}</dt>
		<dd>{value}</dd>
	{/each}
</dl>

<h2>Activity</h2>
{#if data.timeline.next_before}<p class="meta">Only the latest 100 are shown.</p>{/if}
<ul>
	{#each data.timeline.items as item (item.id)}
		<li>
			<span class="meta">{entryLabel(item.kind)} · {shortWhen(item.at, currentZone())}{item.actor_name ? ` · ${item.actor_name}` : ''}</span>
			<span class="line">{entryLine(item)}</span>
		</li>
	{:else}
		<li class="meta">Nothing yet.</li>
	{/each}
</ul>

<style>
	dl {
		display: grid;
		grid-template-columns: minmax(7rem, max-content) 1fr;
		gap: var(--space-2) var(--space-4);
		max-width: var(--read);
		margin: 0 0 var(--space-6);
	}
	dt,
	.meta {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		color: var(--text-strong);
		overflow-wrap: anywhere;
		white-space: pre-wrap;
	}
	h2 {
		font: var(--t-head);
		color: var(--text-strong);
	}
	ul {
		display: grid;
		gap: var(--space-3);
		max-width: var(--read);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		display: grid;
		border-bottom: 1px solid var(--border);
		padding-bottom: var(--space-2);
	}
	.line {
		overflow-wrap: anywhere;
	}
</style>
