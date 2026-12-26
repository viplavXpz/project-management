<script lang="ts">
	/**
	 * The schedule as a list (D13): on phones (below 768 px) and whenever List is chosen (handy
	 * with a screen reader). By person or by project, then by IST week (Monday to Sunday), four
	 * weeks at a time with Earlier and Later. Each item shows "Lighting" in strong type, then "Lumen
	 * film · 3–7 Dec (5 working days) · Client date 12 Dec", then "Double-booked" as a pill (round
	 * 6, ui 15), is read out as one line, and opens the same details as a bar.
	 * No dragging here. By project each job is listed once, under its project, and says who is on it
	 * ("Nobody" for an open one): the Unassigned group is the by-person view's alone (UI audit 24 Dec,
	 * no. 23: a job stood twice, under its project and under Unassigned).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_RIGHT } from '$lib/ui/icons';
	import { addDays, dayNumber, formatDay, formatRange, weekStart, workingDays } from './dates';
	import type { BarModel, RowModel, TrayGroup } from './layout';
	import type { ViewMode } from './types';

	let {
		rows,
		tray,
		from,
		weekdays,
		holidays,
		loading,
		onpage,
		onopen,
		mode,
		names
	}: {
		rows: RowModel[];
		tray: TrayGroup[];
		/** The first day shown (a Monday); four weeks are shown. */
		from: string;
		weekdays: readonly number[];
		holidays: { date: string; name: string }[];
		loading: boolean;
		onpage: (weeks: number) => void;
		onopen: (bar: BarModel, el: HTMLElement) => void;
		/** By person or by project; read from the rows when not given. */
		mode?: ViewMode;
		/** People's names by id (empty when the viewer may not see them): by project, each job names who is on it. */
		names?: Map<string, string>;
	} = $props();

	const byProject = $derived((mode ?? rows[0]?.kind) === 'project');

	const to = $derived(addDays(from, 27));
	const fromN = $derived(dayNumber(from));
	const toN = $derived(dayNumber(to));
	const holidayDays = $derived(holidays.map((h) => h.date));
	const inRange = $derived(holidays.filter((h) => h.date >= from && h.date <= to));

	interface Week {
		monday: string;
		items: BarModel[];
	}
	interface Group {
		key: string;
		label: string;
		weeks: Week[];
	}

	function weeksOf(bars: BarModel[]): Week[] {
		const byWeek = new Map<string, BarModel[]>();
		for (const b of bars) {
			if (b.endN < fromN || b.startN > toN) continue;
			const monday = weekStart(b.startN < fromN ? from : b.start);
			const list = byWeek.get(monday) ?? [];
			list.push(b);
			byWeek.set(monday, list);
		}
		return [...byWeek.entries()]
			.sort(([a], [b]) => a.localeCompare(b))
			.map(([monday, items]) => ({
				monday,
				items: items.sort((a, b) => a.startN - b.startN || a.name.localeCompare(b.name))
			}));
	}

	const groups = $derived.by(() => {
		const out: Group[] = [];
		for (const row of rows) {
			const weeks = weeksOf(row.bars);
			if (weeks.length) out.push({ key: row.key, label: row.label, weeks });
		}
		// By project the open jobs already stand under their project, with "Nobody" on them.
		if (byProject) return out;
		const unassigned = weeksOf(tray.flatMap((g) => g.items));
		if (unassigned.length) out.push({ key: 'tray', label: 'Unassigned', weeks: unassigned });
		return out;
	});

	const trayCount = $derived(byProject ? 0 : tray.reduce((n, g) => n + g.items.length, 0));

	/** Who is on a job, by project: the names, or "Nobody". A band (a milestone with tasks) is its tasks' work: none. */
	function who(b: BarModel): string {
		if (b.kind === 'band') return '';
		if (b.people.length === 0) return 'Nobody';
		const known = b.people.map((id) => names?.get(id)).filter((n): n is string => !!n);
		return known.length === b.people.length ? known.join(' and ') : '';
	}

	function line(b: BarModel): string {
		const days = workingDays(b.start, b.end, weekdays, holidayDays);
		const person = byProject ? who(b) : '';
		const parts = [
			b.name,
			b.projectName,
			...(person ? [person] : []),
			`${formatRange(b.start, b.end)} (${days} working ${days === 1 ? 'day' : 'days'})`
		];
		if (b.agreedDate) parts.push(`Client date ${formatDay(b.agreedDate)}`);
		if (b.doubleBooked) parts.push('Double-booked');
		if (b.pendingChange) parts.push('Change waiting for the client');
		if (b.done) parts.push('Done');
		return parts.join(', ');
	}

	/** Line 2 of an item: project · who · dates · client date (round 6, ui 15). */
	function sub(b: BarModel): string {
		const days = workingDays(b.start, b.end, weekdays, holidayDays);
		const person = byProject ? who(b) : '';
		return [
			b.projectName,
			...(person ? [person] : []),
			`${formatRange(b.start, b.end)} (${days} working ${days === 1 ? 'day' : 'days'})`,
			...(b.agreedDate ? [`Client date ${formatDay(b.agreedDate)}`] : [])
		].join(' · ');
	}

	/** What needs a look, as pills under the dates. */
	function flags(b: BarModel): { text: string; tone: string }[] {
		return [
			...(b.doubleBooked ? [{ text: 'Double-booked', tone: 'red' }] : []),
			...(b.pendingChange ? [{ text: 'Change waiting for the client', tone: 'blue' }] : []),
			...(b.done ? [{ text: 'Done', tone: 'green' }] : [])
		];
	}
</script>

<section class="list" aria-labelledby="list-heading" data-schedule-list>
	<div class="pager">
		<button type="button" class="btn quiet" onclick={() => onpage(-4)}>Earlier</button>
		<h2 id="list-heading">{formatRange(from, to)}</h2>
		<button type="button" class="btn quiet" onclick={() => onpage(4)}>Later</button>
	</div>
	<!-- One line for the time zone and the holidays (round 3, ui 9: each had its own). -->
	<p class="muted small note">
		Dates are IST.{#if inRange.length}{' '}Holidays: {#each inRange as h, i (h.date)}{i ? ', ' : ''}{formatDay(h.date)} {h.name}{/each}.{/if}{loading ? ' Loading…' : ''}
	</p>
	{#if trayCount > 0}
		<p class="to-unassigned"><a href="#list-unassigned" data-testid="to-unassigned">Unassigned ({trayCount}): milestones and tasks nobody is on</a></p>
	{/if}
	{#if groups.length === 0}
		<p class="muted">Nothing planned in these weeks.</p>
	{/if}
	{#each groups as g (g.key)}
		<section class="group" aria-label={g.label} id={g.key === 'tray' ? 'list-unassigned' : undefined}>
			<h3>{g.label}</h3>
			{#each g.weeks as w (w.monday)}
				<h4>Week of {formatDay(w.monday)}</h4>
				<ul>
					{#each w.items as b (b.key)}
						<li>
							<button
								type="button"
								class="item"
								class:double={b.doubleBooked}
								class:done={b.done}
								data-list-item={b.id}
								aria-label={line(b)}
								onclick={(e) => onopen(b, e.currentTarget)}
							>
								<!-- The milestone, then project · dates, then what needs a look: never one run-on
								     sentence (round 6, ui 15). Read out as one line, as before. -->
								<span class="txt">
									<strong class="name">{b.name}</strong>
									<span class="sub">{sub(b)}</span>
									{#if flags(b).length}<span class="flags">{#each flags(b) as f (f.text)}<span class="ui-pill {f.tone}"><span>{f.text}</span></span>{/each}</span>{/if}
								</span>
								<span class="chev" aria-hidden="true"><Icon path={CHEVRON_RIGHT} size={16} /></span>
							</button>
						</li>
					{/each}
				</ul>
			{/each}
		</section>
	{/each}
</section>

<style>
	.list {
		max-width: 48rem;
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.pager h2 {
		margin: 0;
		font-size: 15px;
		text-align: center;
	}
	.pager .btn {
		min-height: var(--hit);
	}
	.small {
		font-size: 13px;
	}
	.note {
		margin: var(--space-1) 0 0;
	}
	.group {
		margin-top: var(--space-4);
	}
	h3 {
		font-size: 15px;
		margin: 0 0 var(--space-2);
	}
	h4 {
		margin: var(--space-2) 0 var(--space-1);
		font-size: 13px;
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}
	.item {
		width: 100%;
		min-height: var(--hit);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-1);
		color: var(--text);
		font: inherit;
		font-size: 13px;
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.txt {
		flex: 1;
		min-width: 0;
		display: grid;
		gap: 2px;
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.sub {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.flags {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
		margin-top: 2px;
	}
	.flags .ui-pill {
		height: auto;
		min-height: 22px;
		white-space: normal;
	}
	.item.done .name {
		color: var(--text-2);
	}
	.chev {
		flex: none;
		color: var(--text-2);
	}
	.to-unassigned {
		margin: var(--space-2) 0 0;
		min-height: var(--hit);
		display: flex;
		align-items: center;
	}
	.item.double {
		border-color: var(--danger);
		border-left-width: 4px;
	}
	.item.done {
		color: var(--text-2);
	}
</style>
