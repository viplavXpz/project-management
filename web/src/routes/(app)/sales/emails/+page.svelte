<script lang="ts">
	// Every email the reps sent (29 Dec), newest first. Meeting reminders are not listed.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { shortWhen } from '$lib/format';
	import { daysLabel } from '$lib/sales/lead/numbers';
	import { marketOptions } from '$lib/sales/market';
	import { countLine, withFilters } from '$lib/sales/sent-emails';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';

	let { data } = $props();

	const param = (k: string) => page.url.searchParams.get(k) ?? '';
	const from = $derived(param('from'));
	const to = $derived(param('to'));
	const filtered = $derived(['rep_id', 'from', 'to', 'market', 'replied'].some((k) => param(k)));
	const sent = $derived(data.sent);
	const last = $derived(sent.items.length < sent.page_size || sent.page * sent.page_size >= sent.total);

	let range = $state({ start: '', end: '' });
	$effect(() => {
		range = { start: from, end: to };
	});

	function go(change: Record<string, string>) {
		void goto(withFilters(page.url.search, change), { reset: false });
	}
</script>

<svelte:head><title>Sent emails · Sales</title></svelte:head>

<PageHeader title="Sent emails" meta="Emails the reps sent to leads. Meeting reminders are not listed." />

<div class="filters">
	<div class="cell"><Select
		value={param('rep_id') || 'all'}
		options={[{ value: 'all', label: 'All reps' }, ...data.reps.map((r) => ({ value: r.user_id, label: r.name }))]}
		label="Rep"
		testid="sent-rep"
		onValueChange={(v) => go({ rep_id: v === 'all' ? '' : v })}
	/></div>
	<div class="cell"><DateRangePicker
		bind:value={range}
		label="Days"
		text={from && to ? daysLabel(from, to) : undefined}
		onValueChange={(r) => r.start && r.end && go({ from: r.start, to: r.end })}
	/></div>
	<div class="cell"><Select
		value={param('market') || 'all'}
		options={[{ value: 'all', label: 'All markets' }, ...marketOptions()]}
		label="Market"
		testid="sent-market"
		onValueChange={(v) => go({ market: v === 'all' ? '' : v })}
	/></div>
	<div class="cell"><Select
		value={param('replied') || 'all'}
		options={[
			{ value: 'all', label: 'Replied or not' },
			{ value: 'true', label: 'Replied' },
			{ value: 'false', label: 'No reply' }
		]}
		label="Replied"
		testid="sent-replied"
		onValueChange={(v) => go({ replied: v === 'all' ? '' : v })}
	/></div>
	{#if filtered}
		<button type="button" class="btn text" onclick={() => go({ rep_id: '', from: '', to: '', market: '', replied: '' })}>Clear filters</button>
	{/if}
</div>

{#if sent.items.length === 0}
	<EmptyState
		line={filtered || sent.page > 1 ? 'No emails match.' : 'No emails sent yet.'}
		action={filtered || sent.page > 1 ? { label: 'Show all', onclick: () => go({ rep_id: '', from: '', to: '', market: '', replied: '' }) } : undefined}
	/>
{:else}
	<p class="count" data-testid="sent-count">{countLine(sent.total, sent.page, sent.page_size, sent.items.length)}</p>
	<div class="scroll">
		<table data-testid="sent-table">
			<thead>
				<tr>
					<th scope="col">Sent</th>
					<th scope="col">Rep</th>
					<th scope="col">Lead</th>
					<th scope="col">Company</th>
					<th scope="col">To</th>
					<th scope="col">Subject</th>
					<th scope="col" title="Had an attachment">File</th>
					<th scope="col">From</th>
					<th scope="col">Replied</th>
				</tr>
			</thead>
			<tbody>
				{#each sent.items as m (m.id)}
					<tr>
						<td class="num">{shortWhen(m.at)}</td>
						<td title={m.rep_name}>{m.rep_name}</td>
						<td title={m.person_name}><a href="/sales/people/{m.person_id}">{m.person_name}</a></td>
						<td title={m.company_name}>{m.company_name ?? ''}</td>
						<td title={m.to.join(', ')}>{m.to.join(', ')}</td>
						<td class="subject" title={m.subject}>{m.subject || '(no subject)'}</td>
						<td>{m.has_attachments ? 'Yes' : 'No'}</td>
						<td>{m.from_gmail ? 'Gmail' : 'Portal'}</td>
						<td>{m.replied ? 'Yes' : 'No'}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
	{#if sent.page > 1 || !last}
		<nav class="pages" aria-label="Pages">
			<button type="button" class="btn quiet" disabled={sent.page <= 1} onclick={() => go({ page: sent.page > 2 ? String(sent.page - 1) : '' })}>Newer</button>
			<button type="button" class="btn quiet" disabled={last} onclick={() => go({ page: String(sent.page + 1) })}>Older</button>
		</nav>
	{/if}
{/if}

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	.cell {
		flex: 0 1 11rem;
		min-width: 0;
	}
	@media (max-width: 767px) {
		.cell {
			flex: 1 1 100%;
		}
	}
	.count {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.scroll {
		overflow-x: auto;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font: var(--t-label);
		font-weight: 400;
	}
	th,
	td {
		padding: var(--space-2) 6px;
		border-bottom: 1px solid var(--border);
		text-align: left;
		white-space: nowrap;
	}
	th {
		color: var(--text-2);
	}
	td {
		max-width: 7rem;
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--text-strong);
	}
	td.num {
		max-width: none;
	}
	td.subject {
		max-width: 12rem;
	}
	td a {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.pages {
		display: flex;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
</style>
