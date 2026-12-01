<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { codeText } from '$lib/admin/errors';
	import { toast } from '$lib/ui/toast.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import BarDetails from '$lib/schedule/BarDetails.svelte';
	import ChangeDialog from '$lib/schedule/ChangeDialog.svelte';
	import ConsentDialog from '$lib/schedule/ConsentDialog.svelte';
	import CrossingDialog from '$lib/schedule/CrossingDialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { ChangeFlow } from '$lib/schedule/change.svelte';
	import { DragController, finePointer } from '$lib/schedule/drag.svelte';
	import Legend from '$lib/schedule/Legend.svelte';
	import ScheduleList from '$lib/schedule/ScheduleList.svelte';
	import Timeline from '$lib/schedule/Timeline.svelte';
	import UnassignedTray from '$lib/schedule/UnassignedTray.svelte';
	import { addDays, dayNumber } from '$lib/schedule/dates';
	import { buildLayout, freePeople, type BarModel } from '$lib/schedule/layout';
	import { DAY_WIDTH, ZOOMS, ZOOM_LABEL, type ProjectInfo, type ScheduleView, type ViewMode, type Zoom } from '$lib/schedule/types';
	import { ScheduleWindow } from '$lib/schedule/window.svelte';

	/**
	 * The schedule page's body, drawn once the first window has arrived (the route streams it, so
	 * the page's frame paints before the window is fetched and parsed).
	 */
	let {
		data
	}: {
		data: {
			schedule: ScheduleView;
			projectInfo: Record<string, ProjectInfo>;
			view: ViewMode;
			zoom: Zoom;
			from: string;
			list: boolean;
			listFrom: string;
		};
	} = $props();

	// The first window comes from the server; the store refetches as the view moves.
	// svelte-ignore state_referenced_locally
	const store = new ScheduleWindow(data.schedule);
	$effect(() => store.keepFresh());

	const schedule = $derived(store.data ?? data.schedule);
	const namesVisible = $derived(schedule.names_visible);

	// svelte-ignore state_referenced_locally
	let mode = $state<ViewMode>(data.view);
	// svelte-ignore state_referenced_locally
	let zoom = $state<Zoom>(data.zoom);
	// svelte-ignore state_referenced_locally
	let listForced = $state(data.list);
	// svelte-ignore state_referenced_locally
	let listFrom = $state(data.listFrom);
	// svelte-ignore state_referenced_locally
	let firstDay = $state(data.from);
	// svelte-ignore state_referenced_locally
	const startN = dayNumber(data.from);
	const CANVAS_BEFORE = 365;
	const canvasStartN = startN - CANVAS_BEFORE;
	const canvasDays = CANVAS_BEFORE * 2 + 1;

	// Without people's names there is no by-person view (D1).
	const effectiveMode = $derived<ViewMode>(namesVisible ? mode : 'project');

	// "Hide finished" is remembered per browser (D2, off by default).
	const HIDE_KEY = 'xp.schedule.hideFinished';
	let hideFinished = $state(false);
	$effect(() => {
		try {
			hideFinished = localStorage.getItem(HIDE_KEY) === '1';
		} catch {
			// Storage blocked: the default stands.
		}
	});
	function setHideFinished(v: boolean) {
		hideFinished = v;
		try {
			localStorage.setItem(HIDE_KEY, v ? '1' : '0');
		} catch {
			// Storage blocked: the choice lasts for this page only.
		}
	}

	const layout = $derived(buildLayout(schedule, effectiveMode, { hideFinished }));
	const names = $derived(
		new Map(schedule.people.filter((p) => p.name).map((p) => [p.id, p.name as string]))
	);
	// svelte-ignore state_referenced_locally
	const projectInfo = new Map<string, ProjectInfo>(Object.entries(data.projectInfo));

	// The summary above the rows (D11), for the projects in this window.
	const summary = $derived.by(() => {
		let waiting = 0;
		let atRisk = 0;
		let late = 0;
		for (const p of schedule.projects) {
			const info = projectInfo.get(p.id);
			if (!info) continue;
			if (info.turn === 'client') waiting++;
			if (info.health === 'at_risk') atRisk++;
			if (info.health === 'late') late++;
		}
		const parts = [];
		if (waiting) parts.push(`${waiting} waiting on client`);
		if (atRisk) parts.push(`${atRisk} at risk`);
		if (late) parts.push(`${late} late`);
		return parts.join(' · ');
	});

	// Keep the address in step (view, zoom, first day, list), without reloading.
	let urlTimer: ReturnType<typeof setTimeout> | null = null;
	$effect(() => {
		const params = new URLSearchParams();
		params.set('view', effectiveMode);
		params.set('zoom', zoom);
		params.set('from', firstDay);
		if (listForced) params.set('list', '1');
		const next = `${page.url.pathname}?${params}`;
		if (urlTimer) clearTimeout(urlTimer);
		urlTimer = setTimeout(() => {
			if (`${location.pathname}${location.search}` !== next) void goto(next, { replace: true, shallow: true });
		}, 300);
	});

	let timeline: ReturnType<typeof Timeline> | undefined = $state();

	// Changing work (S2): the flow sends and answers; the controller drags bars with the pointer.
	const itemNames = $derived(
		new Map([...schedule.milestones.map((m) => [m.id, m.name] as const), ...schedule.tasks.map((t) => [t.id, t.name] as const)])
	);
	const free = (span: { start: string; end: string }) =>
		freePeople(schedule, span)
			.map((id) => names.get(id))
			.filter((n): n is string => !!n);
	// svelte-ignore state_referenced_locally
	const flow = new ChangeFlow({
		refresh: () => store.refresh(),
		names: () => names,
		itemNames: () => itemNames,
		free: (span) => free(span)
	});
	// svelte-ignore state_referenced_locally
	const drag = new DragController({
		dayWidth: () => DAY_WIDTH[zoom],
		view: () => effectiveMode,
		scroller: () => document.querySelector<HTMLElement>('[data-timeline]'),
		onchange: async (bar, parts) => {
			// A task that may not stretch its milestone was kept inside it: say so (gate C-2).
			if (parts.kept) toast(codeText('needs_milestone_edit'), 'warning', 8000);
			const { kept: _kept, ...ask } = parts;
			if (!ask.dates && !ask.assignee) return;
			await flow.submit(bar, ask);
		}
	});
	const canDrag = $derived(schedule.can_edit && !listForced);
	let fine = $state(false);
	$effect(() => {
		fine = finePointer();
	});

	// The list is drawn only where it is seen: below 768 px (phones, D13) or when List is chosen.
	// Drawing it always cost a big window's four weeks of every row for nothing on a desktop.
	const NARROW = '(max-width: 767px)';
	let narrow = $state(typeof matchMedia !== 'undefined' && matchMedia(NARROW).matches);
	$effect(() => {
		const q = matchMedia(NARROW);
		const on = () => (narrow = q.matches);
		on();
		q.addEventListener('change', on);
		return () => q.removeEventListener('change', on);
	});

	// Details of a tray or list item (the timeline opens its own for bars).
	let details = $state<{ bar: BarModel; el: HTMLElement } | null>(null);
	let detailsOpen = $state(false);
	function openDetails(bar: BarModel, el: HTMLElement) {
		details = { bar, el };
		detailsOpen = true;
	}

	// A bar that can be changed opens the Change dialog (keyboard and tap); the rest, the details.
	let changing = $state<BarModel | null>(null);
	let changeOpen = $state(false);
	function openBar(bar: BarModel, el: HTMLElement) {
		if (schedule.can_edit && (bar.editable || bar.canAssign)) {
			changing = bar;
			changeOpen = true;
		} else openDetails(bar, el);
	}

	function pageList(weeks: number) {
		listFrom = addDays(listFrom, weeks * 7);
		const from = dayNumber(listFrom);
		store.ensure(from, from + 27);
	}

	const tabs = $derived(
		namesVisible
			? [
					{ value: 'person', label: 'By person' },
					{ value: 'project', label: 'By project' }
				]
			: [{ value: 'project', label: 'By project' }]
	);
</script>

<svelte:head><title>Schedule · Xperienz</title></svelte:head>

<div class="top">
	<h1>Schedule</h1>
	{#if summary}<p class="summary">{summary}</p>{/if}
</div>

<div class="controls">
	<label class="zoom timeline-only" class:hidden={listForced}>
		<span>Zoom</span>
		<select class="field" bind:value={zoom}>
			{#each ZOOMS as z (z)}<option value={z}>{ZOOM_LABEL[z]}</option>{/each}
		</select>
	</label>
	<button
		type="button"
		class="btn secondary small timeline-only"
		class:hidden={listForced}
		onclick={() => timeline?.scrollToDay(dayNumber(schedule.today))}>Today</button
	>
	<label class="check">
		<input type="checkbox" checked={hideFinished} onchange={(e) => setHideFinished(e.currentTarget.checked)} />
		Hide finished
	</label>
	<button
		type="button"
		class="btn secondary small list-toggle"
		aria-pressed={listForced}
		onclick={() => (listForced = !listForced)}>List</button
	>
	{#if store.loading}<span class="muted small" role="status">Loading…</span>{/if}
</div>
{#if store.error}<p class="error" role="alert">{store.error}</p>{/if}
{#if !schedule.can_edit}
	<p class="muted small">You can look at the schedule but not change it here.</p>
{/if}

<Tabs
	label="Schedule views"
	{tabs}
	bind:value={() => effectiveMode, (v) => (mode = v as ViewMode)}
>
	{#snippet panel(_tab: string)}
		{#if !listForced}
			<div class="timeline-only">
				<Timeline
					bind:this={timeline}
					data={schedule}
					rows={layout.rows}
					{zoom}
					{canvasStartN}
					{canvasDays}
					{startN}
					{projectInfo}
					{names}
					onvisible={(first, last) => store.ensure(first, last)}
					onfirstday={(d) => (firstDay = d)}
					onopen={openBar}
					drag={canDrag && fine ? drag : undefined}
					saving={flow.saving}
				/>
				<Legend holidays={schedule.holidays} />
				<UnassignedTray
					groups={layout.tray}
					onopen={openBar}
					drag={canDrag && fine ? drag : undefined}
					personView={effectiveMode === 'person'}
				/>
			</div>
		{/if}
		{#if listForced || narrow}
			<div class="list-only" class:forced={listForced}>
				<ScheduleList
					rows={layout.rows}
					tray={layout.tray}
					from={listFrom}
					weekdays={schedule.weekdays}
					holidays={schedule.holidays}
					loading={store.loading}
					onpage={pageList}
					onopen={openBar}
				/>
			</div>
		{/if}
	{/snippet}
</Tabs>

{#if flow.error}
	<FormMessage message={flow.error.message} attempt={flow.error.n} />
{/if}
<div class="sr-only" role="status" aria-live="polite">{flow.announcement}</div>

{#if changing}
	{#key changing.key}
		<ChangeDialog
			bind:open={changeOpen}
			bar={changing}
			{flow}
			weekdays={schedule.weekdays}
			holidays={schedule.holidays.map((h) => h.date)}
			today={schedule.today}
			people={schedule.people}
			{names}
		/>
	{/key}
{/if}
<ConsentDialog {flow} {names} {schedule} />
<CrossingDialog
	{flow}
	{names}
	freeIds={(span) => freePeople(schedule, span)}
	taskCount={(id) => schedule.milestones.find((m) => m.id === id)?.task_count ?? 0}
/>

{#if details}
	<Popover bind:open={detailsOpen} label={`Details: ${details.bar.name}`} anchor={details.el}>
		<BarDetails bar={details.bar} weekdays={schedule.weekdays} holidays={schedule.holidays.map((h) => h.date)} {names} />
	</Popover>
{/if}

<style>
	.top {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2) var(--space-4);
	}
	.summary {
		margin: 0;
		color: var(--text-2);
	}
	.controls {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		margin-bottom: var(--space-3);
	}
	.controls .btn,
	.check {
		min-height: 44px;
	}
	.zoom {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
		white-space: nowrap;
	}
	.zoom :global(select) {
		width: auto;
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.small {
		font-size: 0.85rem;
	}
	.error {
		color: var(--danger);
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	.hidden {
		display: none !important;
	}
	.list-only {
		display: none;
	}
	.list-only.forced {
		display: block;
	}
	/* D13: phones get the list. The timeline is not drawn there (it measures zero width). */
	@media (max-width: 767px) {
		.timeline-only {
			display: none !important;
		}
		.list-only {
			display: block;
		}
		.list-toggle {
			display: none;
		}
	}
</style>
