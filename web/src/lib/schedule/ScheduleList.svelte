<script lang="ts">
	/**
	 * The schedule as a list (D13): on phones (below 768 px) and whenever List is chosen (handy
	 * with a screen reader). By person or by project, then by IST week (Monday to Sunday), four
	 * weeks at a time with Earlier and Later. Each item reads "Lighting · LUM · 3–7 Dec (5
	 * working days) · ◆ client date 12 Dec · Double-booked" and opens the same details as a bar.
	 * No dragging here.
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_RIGHT } from '$lib/ui/icons';
	import { addDays, dayNumber, formatDay, formatRange, weekStart, workingDays } from './dates';
	import type { BarModel, RowModel, TrayGroup } from './layout';

	let {
		rows,
		tray,
		from,
		weekdays,
		holidays,
		loading,
		onpage,
		onopen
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
	} = $props();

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
		const unassigned = weeksOf(tray.flatMap((g) => g.items));
		if (unassigned.length) out.push({ key: 'tray', label: 'Unassigned', weeks: unassigned });
		return out;
	});

	const trayCount = $derived(tray.reduce((n, g) => n + g.items.length, 0));

	function line(b: BarModel): string {
		const days = workingDays(b.start, b.end, weekdays, holidayDays);
		const parts = [
			b.name,
			b.projectName,
			`${formatRange(b.start, b.end)} (${days} working ${days === 1 ? 'day' : 'days'})`
		];
		if (b.agreedDate) parts.push(`Client date ${formatDay(b.agreedDate)}`);
		if (b.doubleBooked) parts.push('Double-booked');
		if (b.pendingChange) parts.push('Change waiting for the client');
		if (b.done) parts.push('Done');
		return parts.join(', ');
	}
</script>

<section class="list" aria-labelledby="list-heading" data-schedule-list>
	<div class="pager">
		<button type="button" class="btn quiet" onclick={() => onpage(-4)}>Earlier</button>
		<h2 id="list-heading">{formatRange(from, to)}</h2>
		<button type="button" class="btn quiet" onclick={() => onpage(4)}>Later</button>
	</div>
	<p class="muted small">Dates are IST.{loading ? ' Loading…' : ''}</p>
	{#if inRange.length}
		<p class="holidays">
			Holidays: {#each inRange as h, i (h.date)}{i ? ', ' : ''}{formatDay(h.date)} {h.name}{/each}
		</p>
	{/if}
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
								onclick={(e) => onopen(b, e.currentTarget)}
							>
								<span class="txt">{line(b)}</span>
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
