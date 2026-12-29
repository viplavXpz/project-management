<script lang="ts">
	/** The numbers of one cut, a total at the foot, and the reasons for "not going ahead". */
	import { page } from '$app/state';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { teamReportText } from '../market';
	import { HELP, KEY_COLUMNS, PER_100, availableColumns, cells, cutLabel, daysLabel, groupName, per100, reportSections, rowGroups, rowLabel, startsLine, type NumbersResponse, type NumbersRow } from './numbers';

	let { numbers }: { numbers: NumbersResponse } = $props();
	const withList = $derived(numbers.by === 'list');
	// A team view comes grouped by market, whatever the cut (by rep, week, list, segment, country).
	const sections = $derived(numbers.sections ?? []);
	const groups = $derived(rowGroups(numbers.rows, sections));
	// With one row the Total would repeat it: it is not drawn.
	const showTotal = $derived(numbers.rows.length > 1 || sections.length > 0);

	async function copy() {
		const text = teamReportText(daysLabel(numbers.from, numbers.to), reportSections(numbers.rows, sections, numbers.by), numbers.totals);
		try {
			await navigator.clipboard.writeText(text);
			toast('Report copied');
		} catch {
			toast('Could not copy. Try again.', 'error');
		}
	}
	const starts = $derived(startsLine(numbers.by, numbers.from, numbers.rows, (numbers as { first_call_on?: string | null }).first_call_on));

	// The four numbers that judge a rep until the person chooses more under Columns; the choice is
	// kept on this device.
	const KEPT = 'numbers-columns';
	let chosen = $state<string[]>(KEY_COLUMNS);
	$effect(() => {
		try {
			const kept: unknown = JSON.parse(localStorage.getItem(KEPT) ?? 'null');
			if (Array.isArray(kept)) chosen = kept.map(String);
		} catch {
			/* nothing kept: the four */
		}
	});
	function toggle(label: string, on: boolean) {
		chosen = on ? [...chosen, label] : chosen.filter((l) => l !== label);
		try {
			localStorage.setItem(KEPT, JSON.stringify(chosen));
		} catch {
			/* private mode */
		}
	}
	const available = $derived(availableColumns(page.data.me?.calling_on, [numbers.totals, ...numbers.rows]));
	const columns = $derived(available.filter((c) => chosen.includes(c.label)));
	const choices = $derived([...available.map((c) => c.label), ...(withList ? [PER_100] : [])]);
	const showPer100 = $derived(withList && chosen.includes(PER_100));
	const span = $derived(columns.length + 1 + (showPer100 ? 1 : 0));

	// The explanations are open the first time, then stay as the person leaves them.
	const SEEN = 'numbers-means-seen';
	let meansOpen = $state(true);
	$effect(() => {
		try {
			if (localStorage.getItem(SEEN) === '1') meansOpen = false;
		} catch {
			/* private mode: stay open */
		}
	});
	function meansToggled(e: Event) {
		meansOpen = (e.currentTarget as HTMLDetailsElement).open;
		try {
			if (!meansOpen) localStorage.setItem(SEEN, '1');
		} catch {
			/* nothing to keep it in */
		}
	}
</script>

{#snippet total(t: NumbersRow, label: string, testid: string)}
	<tr class="total" data-testid={testid}>
		<th scope="row">{label}</th>
		{#each cells(t, columns) as c (c.label)}<td class="num" class:key={c.key} data-label={c.label}>{c.value}</td>{/each}
		{#if showPer100}<td></td>{/if}
	</tr>
{/snippet}

{#if numbers.rows.length === 0}
	<EmptyState line="No calls or meetings in these days." testid="numbers-empty" />
{:else}
	<!-- The same heading as every list: its name and its count in a grey pill. The table's own
	     buttons stand on its line. -->
	<div class="bar">
		<h2 class="heading" data-testid="numbers-count">{groupName(numbers.by)} <span class="pill">{numbers.rows.length}</span></h2>
		{#if starts}<p class="starts" data-testid="numbers-starts">{starts}</p>{/if}
		<span class="gap"></span>
		<Popover label="Columns" titled align="end">
			{#snippet trigger({ props })}
				<button {...props} type="button" class="btn quiet" data-testid="numbers-columns">Columns</button>
			{/snippet}
			<div class="choices">
				{#each choices as label (label)}
					<label class="check"><input type="checkbox" checked={chosen.includes(label)} onchange={(e) => toggle(label, e.currentTarget.checked)} /> {label}</label>
				{/each}
			</div>
		</Popover>
		{#if sections.length > 0}
			<button type="button" class="btn quiet" onclick={copy} data-testid="team-report-copy">Copy team report for WhatsApp</button>
		{/if}
	</div>
	<table class="data numbers" aria-label="Numbers by {cutLabel(numbers.by).toLowerCase()}">
		<thead>
			<tr>
				<th scope="col">{cutLabel(numbers.by)}</th>
				{#each columns as c, i (c.label)}
					<th scope="col" class="num">
						<Tooltip text={HELP[c.label]}>
							{#snippet children({ props })}
								<button type="button" class="hdr" {...props} aria-describedby="numbers-help-{i}">{c.label}</button>
							{/snippet}
						</Tooltip>
						<span class="hdr-card">{c.label}</span>
						<span id="numbers-help-{i}" class="sr-only">{HELP[c.label]}</span>
					</th>
				{/each}
				{#if showPer100}<th scope="col" class="num">{PER_100}</th>{/if}
			</tr>
		</thead>
		{#each groups as g (g.section?.label ?? '')}
			<tbody>
				{#if g.section}
					<tr class="section" data-testid="numbers-section"><th scope="colgroup" colspan={span}>{g.section.label}</th></tr>
				{/if}
				{#each g.rows as r (r.key)}
					<!-- Cut by rep, everyone who takes leads has a row; one with no calls is dimmed, never left out (7.2). -->
					<tr data-testid="numbers-row" class:zero={r.dials === 0 && r.meetings === 0}>
						<th scope="row" class="name" data-label={cutLabel(numbers.by)} title={rowLabel(numbers.by, r)}><span>{rowLabel(numbers.by, r)}</span></th>
						{#each cells(r, columns) as c (c.label)}<td class="num" class:key={c.key} data-label={c.label}>{c.value}</td>{/each}
						{#if showPer100}<td class="num" data-label={PER_100}>{per100(r)}</td>{/if}
					</tr>
				{/each}
				{#if g.section}
					{@render total(g.section.totals, `${g.section.label} total`, 'numbers-section-total')}
				{/if}
			</tbody>
		{/each}
		{#if showTotal}
			<tfoot>
				{@render total(numbers.totals, 'Total', 'numbers-total')}
			</tfoot>
		{/if}
	</table>
	<!-- The column words are on hover for a mouse; this is the same for a finger. -->
	<details class="means" data-testid="numbers-means" open={meansOpen} ontoggle={meansToggled}>
		<summary>What these columns mean</summary>
		<dl>
			{#each available as c (c.label)}
				<div><dt>{c.label}</dt><dd>{HELP[c.label]}</dd></div>
			{/each}
		</dl>
	</details>
{/if}

{#if numbers.reasons.length > 0}
	<section aria-labelledby="reasons-h" class="reasons">
		<h2 id="reasons-h" class="label">Why not going ahead</h2>
		<ul data-testid="numbers-reasons">
			{#each numbers.reasons as r (r.reason)}
				<li><span>{r.reason}</span> <span class="muted">{r.count}</span></li>
			{/each}
		</ul>
	</section>
{/if}

<style>
	tr.zero > :global(th),
	tr.zero > :global(td) {
		color: var(--text-2);
	}
	.numbers {
		margin-bottom: var(--space-5);
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-bottom: var(--space-2);
	}
	.gap {
		flex: 1;
	}
	.choices {
		display: grid;
		gap: var(--space-2);
	}
	/* A long list name is one line, in full on hover. */
	@media (min-width: 1024px) {
		th.name {
			width: 40%;
			max-width: 0;
		}
		th.name span {
			display: block;
			overflow: hidden;
			white-space: nowrap;
			text-overflow: ellipsis;
		}
	}
	.heading {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.pill {
		display: inline-flex;
		align-items: center;
		min-height: 20px;
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	.means {
		margin: 0 0 var(--space-5);
	}
	.means summary {
		padding-block: 3px;
		color: var(--text-2);
		font: var(--t-label);
	}
	.means dl {
		display: grid;
		gap: var(--space-2);
		margin: var(--space-3) 0 0;
	}
	.means dt {
		font: var(--t-label);
		color: var(--text-strong);
	}
	.means dd {
		margin: 0;
		color: var(--text-2);
	}
	tbody th,
	tfoot th {
		color: var(--text-strong);
		font-weight: 600;
	}
	tr.total > :global(td),
	tr.total > :global(th),
	tr.section > th {
		font-weight: 600;
		color: var(--text-strong);
	}
	tfoot td,
	tfoot th {
		font-weight: 600;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	/* The four columns that judge a rep are darker; the rest are lighter. One weight in a body row
	   (round 7, 3.5: bold and regular figures side by side read as totals): only totals are bold. */
	td.num {
		color: var(--text-2);
	}
	td.num.key {
		color: var(--text-strong);
	}
	.starts {
		margin: 0;
		color: var(--text-2);
	}
	/* A heading word that has a hover explanation: it looks like the heading, with a dotted line. */
	.hdr {
		padding: 3px 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: inherit;
		cursor: help;
		text-decoration: underline dotted;
		text-underline-offset: 4px;
	}
	.hdr-card {
		display: none;
	}
	.reasons ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}
	.muted {
		margin-left: var(--space-2);
		color: var(--text-2);
	}
	@media (max-width: 899px) {
		.numbers,
		.numbers tbody,
		.numbers tfoot {
			display: block;
		}
		/* The header row is for screen readers here (a card has its labels beside the numbers): its
		   explanation buttons are not drawn, so a keyboard does not stop on them unseen; the words stay. */
		.numbers .hdr {
			display: none;
		}
		.numbers .hdr-card {
			display: inline;
		}
		.numbers thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.numbers tr {
			display: grid;
			gap: var(--space-1);
			padding: var(--space-3) var(--space-4);
		}
		.numbers td {
			display: flex;
			justify-content: space-between;
			padding: 0;
			text-align: right;
		}
		.numbers td[data-label]::before {
			content: attr(data-label);
			color: var(--text-2);
			/* The total's labels read like every card's; its numbers stay bold. */
			font-weight: 400;
		}
		.numbers th {
			padding: 0;
			border-top: 0;
		}
		.numbers td {
			border-top: 0;
		}
		.numbers tr.section {
			display: block;
		}
		.numbers :global(tbody tr),
		.numbers :global(tfoot tr) {
			border-top: 1px solid var(--border);
		}
	}
</style>
