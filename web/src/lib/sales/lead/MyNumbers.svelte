<script lang="ts">
	/** One rep's numbers: the end-of-day report to copy, then the chosen period. Only that rep's
	 *  own figures; nobody is ranked or compared with anyone. */
	import { page } from '$app/state';
	import type { components } from '$lib/api/schema';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Meter from '$lib/ui/Meter.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { shortDay, showsTalk } from './numbers';
	import { change, duration, reportText, share } from './report';

	type RepNumbers = components['schemas']['RepNumbers'];
	type Period = 'today' | 'week' | 'month' | 'custom';
	/** The calls that count (round 7, 3.2), sent beside every call logged; read loosely, so an
	 *  older server (or API types not yet regenerated) still draws the logged figure alone. */
	type Counted = { counted?: number | null };

	let {
		numbers,
		period,
		ondays
	}: {
		numbers: RepNumbers;
		period: Period;
		/** Ask for another report day or another period (the address's own words). */
		ondays: (ask: { day?: string; period?: Period; from?: string; to?: string }) => void;
	} = $props();

	const PERIODS: { value: Period; label: string }[] = [
		{ value: 'today', label: 'Today' },
		{ value: 'week', label: 'This week' },
		{ value: 'month', label: 'This month' }
	];

	const report = $derived(numbers.report);
	const text = $derived(reportText(report));
	/** The calls that count (round 7, 3.2: four "called today" numbers for one rep): every call
	 *  logged (call records, and a status set by hand with no call record), and, under it, those the
	 *  calls target counts (call records, not a miss logged again in the same half-day). */
	const periodCounted = $derived((numbers.period as RepNumbers['period'] & Counted).counted);
	const uid = $props.id();
	let day = $state('');
	let range = $state({ start: '', end: '' });
	$effect(() => {
		day = numbers.report.day;
		range = { start: numbers.period.from, end: numbers.period.to };
	});

	async function copy() {
		try {
			await navigator.clipboard.writeText(text);
			toast('Report copied');
		} catch {
			toast('Could not copy. Select the text and copy it yourself.', 'error');
		}
	}

	const now = $derived(numbers.period.totals);
	const results = $derived(numbers.period.results);
	type Tile = { label: string; value: string; sub?: string; help?: string };
	const calling = $derived<Tile[]>([
		{
			label: 'Calls',
			// Two lines, so the value never wraps in its tile.
			value: periodCounted == null ? String(now.calls) : `${now.calls} logged`,
			sub: periodCounted == null ? undefined : `${periodCounted} counted`,
			help: 'Logged: every call saved, a status you set after a call from your own phone included. Counted: the calls your target counts'
		},
		// D11 (the owner, 23 Dec): calls logged by hand against those started with the Call button.
		// Not "Via the portal" (round 4, ui): with the portal's calling off, "portal" read as its
		// dialler. A press of "Call from my phone" counts as the Call button (round 5, sdr #2);
		// Log outcome or a status set by hand is logged by hand.
		{ label: 'Logged by hand', value: String(now.by_hand), help: 'Calls saved with Log outcome or a status, made from your own phone' },
		{ label: 'With the Call button', value: String(now.via_portal), help: 'Calls started with the Call button on a lead or on Today' },
		{ label: 'People called', value: String(now.people_called), help: 'Different leads called, answered or not' },
		{ label: 'Leads reached', value: String(now.people_reached) },
		{ label: 'Emails sent', value: String(numbers.period.emails_sent ?? 0), help: 'Emails sent to leads, meeting reminders aside' },
		{ label: 'Pick-up rate', value: share(now.connected, now.calls), help: 'Answered calls out of all calls' },
		// Not "Connect rate" (UI audit 23 Dec): beside "Connected Calls" in the report it read as the
		// answered calls. It is the calls whose number worked at all, answered or not.
		{ label: 'Number worked', value: share(now.reachable, now.calls), help: 'Calls to a number that worked, answered or not, out of all calls. A call marked Not contactable does not count' },
		// One empty mark for both (round 4, ui no. 19: "0 sec" beside "–").
		...(showsTalk(page.data.me?.calling_on, now)
			? [
					{ label: 'Talk time', value: now.talk_s ? duration(now.talk_s) : '–' },
					{ label: 'Average talk', value: now.timed ? duration(Math.round(now.talk_s / now.timed)) : '–', help: 'Per answered call with a recorded length' }
				]
			: [])
	]);
	const meetings = $derived([
		{ label: 'Meetings booked', value: results.meetings_booked },
		{ label: 'Discovery calls done', value: results.discovery_done },
		{ label: 'Onboarded', value: results.onboarded },
		{ label: 'No-shows', value: results.no_shows }
	]);
	const trend = $derived.by(() => {
		const before = numbers.previous.totals;
		const was = numbers.previous.results;
		return [
			{ label: 'Calls', now: now.calls, was: before.calls },
			{ label: 'Answered calls', now: now.connected, was: before.connected },
			{ label: 'Leads reached', now: now.people_reached, was: before.people_reached },
			{ label: 'Meetings booked', now: results.meetings_booked, was: was.meetings_booked },
			{ label: 'Discovery calls done', now: results.discovery_done, was: was.discovery_done },
			{ label: 'Onboarded', now: results.onboarded, was: was.onboarded }
		];
	});

	const mostOutcomes = $derived(Math.max(1, ...numbers.outcomes.map((o) => o.count)));
	const mostCalls = $derived(Math.max(1, ...numbers.by_day.map((d) => d.calls)));
	const days = (from: string, to: string) => (from === to ? shortDay(from) : `${shortDay(from)} to ${shortDay(to)}`);
	/** The comparison's headings on a phone, short (round 4, ui no. 19: "21 Dec / to 25 / Dec" took
	 *  three lines): this period and the one before it, by name. */
	const SHORT: Record<Period, [string, string]> = {
		today: ['Today', 'Yesterday'],
		week: ['This week', 'Last week'],
		month: ['This month', 'Last month'],
		custom: ['Chosen days', 'Before']
	};
</script>

<div class="columns">
	<section class="card report" aria-labelledby="report-head" data-testid="day-report">
		<div class="top">
			<h2 id="report-head">End-of-day report</h2>
			<DatePicker bind:value={day} label="Report day" max={numbers.today} today={numbers.today} testid="report-day" onValueChange={(d) => d && ondays({ day: d })} />
		</div>
		<pre data-testid="report-text">{text}</pre>
		{#if report.unsaved > 0}
			<p class="meta">{report.unsaved === 1 ? '1 call has' : `${report.unsaved} calls have`} no outcome saved yet, so {report.unsaved === 1 ? 'it is' : 'they are'} in no status line.</p>
		{/if}
		<div><button type="button" class="btn" onclick={copy} data-testid="report-copy">Copy for WhatsApp</button></div>
	</section>

	<div class="rest">
		<div class="periods" role="group" aria-label="Period">
			{#each PERIODS as p (p.value)}
				<button type="button" class="btn quiet small choice" aria-pressed={period === p.value} onclick={() => ondays({ period: p.value })}>{p.label}</button>
			{/each}
			<div class="range">
				<DateRangePicker
					bind:value={range}
					label="Chosen dates"
					max={numbers.today}
					today={numbers.today}
					onValueChange={(r) => r.start && r.end && ondays({ period: 'custom', from: r.start, to: r.end })}
				/>
			</div>
		</div>

		<section aria-labelledby="calling-head">
			<h2 id="calling-head">Calling</h2>
			<div class="target" data-testid="target">
				<span>Today: {numbers.today_calls} of {numbers.target} calls</span>
				<span class="goal"
					><Meter value={numbers.today_calls} max={numbers.target} label="Called today" valuetext="{numbers.today_calls} of {numbers.target} calls" /></span
				>
			</div>
			<dl class="stats">
				{#each calling as s, i (s.label)}
					<div>
						<dt>
							{#if s.help}
								<!-- What the number means: on hover or focus of its name. -->
								<Tooltip text={s.help}>
									{#snippet children({ props })}
										<button type="button" class="hdr" {...props} aria-describedby="{uid}-help-{i}">{s.label}</button>
									{/snippet}
								</Tooltip>
							{:else}{s.label}{/if}
						</dt>
						<dd>{s.value}</dd>
						{#if s.sub}<dd class="help">{s.sub}</dd>{/if}
						{#if s.help}<dd class="help said" id="{uid}-help-{i}">{s.help}</dd>{/if}
					</div>
				{/each}
			</dl>
		</section>

		<section aria-labelledby="outcomes-head">
			<h2 id="outcomes-head">Call outcomes</h2>
			{#if numbers.outcomes.length}
				<ul class="bars">
					{#each numbers.outcomes as o (o.code)}
						<li>
							<span class="name" title={o.label}>{o.code} <span class="meta">{o.label}</span></span>
							<span class="track" aria-hidden="true"><i style:width="{(o.count / mostOutcomes) * 100}%"></i></span>
							<span class="n">{o.count}</span>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="meta">No call outcomes in these days.</p>
			{/if}
		</section>

		<section class="line" aria-labelledby="meetings-head">
			<h2 id="meetings-head">Meetings</h2>
			<dl>
				{#each meetings as s (s.label)}
					<div>
						<dt>{s.label}</dt>
						<dd>{s.value}</dd>
					</div>
				{/each}
			</dl>
		</section>

		<section class="line" aria-labelledby="follow-head">
			<h2 id="follow-head">Next actions</h2>
			<dl>
				<div>
					<dt>Due today</dt>
					<dd>{numbers.due_today}</dd>
				</div>
				<div>
					<dt>Overdue</dt>
					<dd>{numbers.overdue}</dd>
				</div>
			</dl>
		</section>
	</div>
</div>

{#if numbers.by_day.length > 1}
	<details>
		<summary><h2 id="days-head">By day</h2></summary>
		<p class="meta legend"><span class="key calls"></span> Calls <span class="key picked"></span> Answered</p>
		<ol class="chart" aria-labelledby="days-head">
			{#each numbers.by_day as d (d.day)}
				<li title="{shortDay(d.day)}: {d.calls} calls, {d.connected} answered">
					<span class="cols" aria-hidden="true">
						<i class="calls" style:height="{(d.calls / mostCalls) * 100}%"></i>
						<i class="picked" style:height="{(d.connected / mostCalls) * 100}%"></i>
					</span>
					<span class="sr-only">{shortDay(d.day)}: {d.calls} calls, {d.connected} answered</span>
					{#if numbers.by_day.length <= 14}<span class="meta" aria-hidden="true">{shortDay(d.day)}</span>{/if}
				</li>
			{/each}
		</ol>
	</details>
{/if}

<details>
	<summary><h2 id="trend-head">Compared with before</h2></summary>
	<table data-testid="trend" aria-labelledby="trend-head">
		<thead>
			<tr>
				<th scope="col"><span class="sr-only">What</span></th>
				<th scope="col"><span class="long">{days(numbers.period.from, numbers.period.to)}</span><span class="short">{SHORT[period][0]}</span></th>
				<th scope="col"><span class="long">{days(numbers.previous.from, numbers.previous.to)}</span><span class="short">{SHORT[period][1]}</span></th>
				<th scope="col">Change</th>
			</tr>
		</thead>
		<tbody>
			{#each trend as t (t.label)}
				<tr>
					<th scope="row">{t.label}</th>
					<td>{t.now}</td>
					<td>{t.was}</td>
					<td>{change(t.now, t.was)}</td>
				</tr>
			{/each}
		</tbody>
	</table>
</details>

<style>
	section,
	details {
		max-width: var(--read);
		margin-bottom: var(--space-4);
	}
	/* A small laptop (29 Dec): the report beside the numbers, so the page is about one screen. */
	@media (min-width: 1024px) {
		.columns {
			display: grid;
			grid-template-columns: minmax(17rem, 22rem) minmax(0, 1fr);
			gap: var(--space-5);
			align-items: start;
		}
		.rest {
			min-width: 0;
		}
	}
	summary {
		padding-block: var(--space-1);
		color: var(--text-2);
		cursor: pointer;
	}
	summary h2 {
		display: inline;
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.card {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-4);
		background: var(--surface-1);
		border-radius: var(--radius-card);
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.top h2 {
		margin: 0;
	}
	pre {
		margin: 0;
		font: var(--t-body);
		color: var(--text-strong);
		white-space: pre-wrap;
		font-variant-numeric: tabular-nums;
	}
	.meta {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* Inside the read width like the rest of the page (UI audit 23 Dec: the picker ran to the
	   window's edge). */
	.periods {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
	.range {
		flex: 1 1 14rem;
		min-width: 0;
	}
	.stats {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(8rem, 1fr));
		gap: var(--space-3);
		margin: 0;
	}
	/* A name with a hover explanation is as tall as one without, so the values line up. */
	.stats dt {
		display: flex;
		align-items: center;
		min-height: 24px;
		font: var(--t-label);
		color: var(--text-2);
	}
	.stats dd {
		margin: 0;
		font: var(--t-title);
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
	}
	.stats dd.help {
		font: var(--t-label);
		color: var(--text-2);
	}
	/* A name with a hover explanation: a dotted line under it. */
	.hdr {
		padding: 3px 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: help;
		text-decoration: underline dotted;
		text-underline-offset: 4px;
	}
	/* The explanation is for a screen reader where there is a pointer; a phone has no hover, so
	   there it is on the page. */
	.stats dd.said {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	@media (max-width: 767px) {
		.stats dd.said {
			position: static;
			width: auto;
			height: auto;
			clip-path: none;
			white-space: normal;
		}
	}
	/* Meetings and next actions: one line each, the name before its numbers. */
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1) var(--space-4);
	}
	.line h2 {
		margin: 0;
		font: var(--t-strong);
	}
	.line dl {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-4);
		margin: 0;
	}
	.line dl div {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
	}
	.line dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	.line dd {
		margin: 0;
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
	}
	.target {
		display: grid;
		gap: var(--space-1);
		margin-bottom: var(--space-3);
	}
	/* The calls meter (the one Today and the team board draw, round 5 ui M9). */
	.goal {
		display: block;
		max-width: 24rem;
	}
	.track {
		display: block;
		height: 8px;
		background: var(--surface-2);
		border-radius: var(--radius-round);
		overflow: hidden;
	}
	.track i {
		display: block;
		height: 100%;
		background: var(--text-2);
	}
	.bars {
		display: grid;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.bars li {
		display: grid;
		grid-template-columns: minmax(8rem, 14rem) 1fr 3ch;
		align-items: center;
		gap: var(--space-3);
	}
	.bars .name {
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.bars .n {
		text-align: right;
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
	}
	.legend {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-2);
	}
	.key {
		width: 10px;
		height: 10px;
	}
	.calls {
		background: var(--control-line);
	}
	.picked {
		background: var(--text-strong);
	}
	.chart {
		display: flex;
		gap: 2px;
		margin: 0;
		padding: 0;
		list-style: none;
		overflow-x: auto;
	}
	.chart li {
		flex: 1 1 0;
		min-width: 6px;
		display: grid;
		justify-items: center;
		gap: var(--space-1);
	}
	.cols {
		display: flex;
		align-items: flex-end;
		justify-content: center;
		gap: 1px;
		width: 100%;
		height: 6rem;
	}
	.cols i {
		display: block;
		width: 40%;
		max-width: 1rem;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-variant-numeric: tabular-nums;
	}
	th,
	td {
		padding: var(--space-2);
		border-bottom: 1px solid var(--border);
		text-align: right;
	}
	tbody th {
		text-align: left;
		font: var(--t-body);
	}
	thead th {
		font: var(--t-label);
		color: var(--text-2);
	}
	/* The dates on a laptop, the period's name on a phone; one of them is drawn (and read). */
	.short {
		display: none;
	}
	@media (max-width: 767px) {
		.long {
			display: none;
		}
		.short {
			display: inline;
		}
	}
</style>
