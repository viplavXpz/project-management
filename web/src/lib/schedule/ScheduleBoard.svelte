<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { codeText } from '$lib/admin/errors';
	import { toast } from '$lib/ui/toast.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import BarDetails from '$lib/schedule/BarDetails.svelte';
	import ChangeDialog from '$lib/schedule/ChangeDialog.svelte';
	import ConsentDialog from '$lib/schedule/ConsentDialog.svelte';
	import CrossingDialog from '$lib/schedule/CrossingDialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { ChangeFlow } from '$lib/schedule/change.svelte';
	import { DragController, finePointer } from '$lib/schedule/drag.svelte';
	import ClashPicker from '$lib/schedule/ClashPicker.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_LEFT, CHEVRON_RIGHT, INFO, LIST } from '$lib/ui/icons';
	import Select from '$lib/ui/Select.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Legend from '$lib/schedule/Legend.svelte';
	import ScheduleList from '$lib/schedule/ScheduleList.svelte';
	import Timeline from '$lib/schedule/Timeline.svelte';
	import UnassignedTray from '$lib/schedule/UnassignedTray.svelte';
	import { addDays, dayNumber, formatRange } from '$lib/schedule/dates';
	import { buildLayout, clashesOf, freePeople, orderRows, takers, type BarModel, type Clash, type Who } from '$lib/schedule/layout';
	import { DAY_WIDTH, ZOOMS, ZOOM_LABEL, type ProjectInfo, type ScheduleView, type ViewMode, type Zoom } from '$lib/schedule/types';
	import { ScheduleWindow } from '$lib/schedule/window.svelte';
	import { loadProjectStarts, scheduleTwinNames } from '$lib/studio/twins';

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

	// Two projects with one name are told apart on every bar, card and row of this page (round 3,
	// ui 11), worked out from the projects on the schedule itself, so a twin the viewer is not on
	// counts too (round 4, stu 5). By the day it was started (from the viewer's project list, as the
	// Projects list says it) or its code, so the names stay put as the board scrolls (round 5, stu 3).
	let starts = $state<Record<string, string>>({});
	$effect(() => {
		let gone = false;
		void loadProjectStarts().then((s) => {
			if (!gone) starts = s;
		});
		return () => {
			gone = true;
		};
	});
	function withTwins(view: ScheduleView): ScheduleView {
		const named = scheduleTwinNames(view.projects, starts, view.today);
		if (Object.keys(named).length === 0) return view;
		return { ...view, projects: view.projects.map((p) => (named[p.id] ? { ...p, name: named[p.id] } : p)) };
	}
	const schedule = $derived(withTwins(store.data ?? data.schedule));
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

	// One clash per person and period (merged); the title's line says who, the list below has them.
	// UX 10.1: the double-bookings come from the people's rows whatever the view, so the list stays
	// under "By project" too.
	const personRows = $derived(effectiveMode === 'person' ? layout.rows : namesVisible ? buildLayout(schedule, 'person', { hideFinished }).rows : []);
	const clashes = $derived(clashesOf(personRows));
	const clashLine = $derived.by(() => {
		if (clashes.length === 0) return '';
		const people = [...new Set(clashes.map((c) => c.person))];
		return people.length === 1
			? `${people[0]} is double-booked ${formatRange(clashes[0].start, clashes[0].end)}`
			: `${people.length} people are double-booked`;
	});
	/** The double-bookings grouped by person, in the order they first come. */
	const clashPeople = $derived.by(() => {
		const out: { person: string; clashes: Clash[] }[] = [];
		for (const c of clashes) {
			const g = out.find((x) => x.person === c.person);
			if (g) g.clashes.push(c);
			else out.push({ person: c.person, clashes: [c] });
		}
		return out;
	});
	/** Up to four job names of a clash, so the row says which jobs it means. */
	function jobNames(c: Clash): string {
		const names = [...new Set(c.jobs.map((j) => j.name))];
		return names.length <= 4 ? names.join(', ') : `${names.slice(0, 4).join(', ')} and ${names.length - 4} more`;
	}
	/** The row's button: show the clash on the timeline (it may be off screen), then open its jobs. */
	function resolveClash(c: Clash) {
		if (!listForced && !narrow) timeline?.scrollToDay(dayNumber(c.start));
		openClash(c);
	}
	// By person: everyone, only people with work, or only people with nothing to do (who can take a job).
	let who = $state<Who>('all');
	const WHO_LABEL: Record<Who, string> = { all: 'Everyone', work: 'People with work', free: 'Free people' };
	/** Round 3, ui 10: people to look at first, then people with work, the idle ones folded under
	 *  one line ("4 with nothing planned: show"); the order lives in `orderRows`. */
	let showIdle = $state(false);
	const ordered = $derived(effectiveMode === 'person' ? orderRows(layout.rows, { who, showIdle }) : { rows: layout.rows, idle: 0 });
	const shownRows = $derived(ordered.rows);
	const idleCount = $derived(ordered.idle);
	/** Round 4, ui 9: the Unassigned jobs wait behind one line ("Unassigned: 14 · Show"), as on the
	 *  phone, so the timeline starts higher; the line still takes a bar dragged onto it. */
	let trayOpen = $state(false);
	const trayCount = $derived(layout.tray.reduce((n, g) => n + g.items.length, 0));
	let clashOpen = $state(false);
	let clashShown = $state<Clash | null>(null);
	function openClash(c: Clash) {
		clashShown = c;
		clashOpen = true;
	}
	// The studio home's "Fix": the double-booking it named opens at once (the address is then tidied).
	onMount(() => {
		const [person, from] = (page.url.searchParams.get('clash') ?? '').split('~');
		if (!person) return;
		const mine = clashes.filter((c) => c.personId === person);
		const c = mine.find((x) => x.start <= from && from <= x.end) ?? mine.find((x) => x.start >= from) ?? mine[0];
		if (c) openClash(c);
	});
	let showAllClashes = $state(false);
	let legendOpen = $state(false);
	/** On a phone, Show, Hide finished and Legend wait behind one "Filters" button (round 3, ui 9). */
	let filtersOpen = $state(false);
	/** Days one press of back or forward moves: about half of what the zoom shows. */
	const STEP: Record<Zoom, number> = { week: 7, '2w': 7, month: 14, quarter: 45, year: 180 };
	function go(dir: -1 | 1) {
		if (listForced || narrow) {
			pageList(dir);
			return;
		}
		timeline?.scrollToDay(dayNumber(firstDay) + dir * STEP[zoom] + 1);
	}
	const freeFor = (bar: BarModel) =>
		takers(schedule, { start: bar.start, end: bar.end })
			.map((t) => ({ ...t, name: names.get(t.id) ?? '' }))
			.filter((p) => p.name && p.id !== clashShown?.personId);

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

<PageHeader title="Schedule" meta={clashLine} />

<div class="controls">
	<div class="nav timeline-only" class:hidden={listForced} role="group" aria-label="Move the schedule">
		<button type="button" class="btn quiet icon" aria-label="Earlier" onclick={() => go(-1)}><Icon path={CHEVRON_LEFT} /></button>
		<button type="button" class="btn quiet" onclick={() => timeline?.scrollToDay(dayNumber(schedule.today))}>Today</button>
		<button type="button" class="btn quiet icon" aria-label="Later" onclick={() => go(1)}><Icon path={CHEVRON_RIGHT} /></button>
	</div>
	<div class="zoom timeline-only" class:hidden={listForced}>
		<span aria-hidden="true">Zoom</span>
		<div class="zoom-select">
			<Select
				id="zoom-select"
				label="Zoom"
				value={zoom}
				onValueChange={(v) => (zoom = v as Zoom)}
				options={ZOOMS.map((z) => ({ value: z, label: ZOOM_LABEL[z] }))}
			/>
		</div>
	</div>
	<!-- The view switches come first, then the filters: at 1366 px the moving and viewing controls
	     fill the first row and the filters the second (round 4, ui 9). On a phone the view switch
	     and "Filters" share a line, in this order for the keyboard too (round 4, ux 8). -->
	{#if tabs.length > 1}
		<div class="seg rows-seg" role="group" aria-label="Rows">
			{#each tabs as t (t.value)}
				<button type="button" class="btn quiet choice" aria-pressed={effectiveMode === t.value} onclick={() => (mode = t.value as ViewMode)} data-testid="mode-{t.value}">{t.label}</button>
			{/each}
		</div>
	{/if}
	<!-- Phone: one button for the three filters, beside the view switch (round 3, ui 9). From
	     768 px the button is not drawn and the filters stand in the row as before. -->
	<button type="button" class="btn quiet filters-toggle" aria-expanded={filtersOpen} aria-controls="schedule-filters" onclick={() => (filtersOpen = !filtersOpen)} data-testid="filters-toggle"
			>Filters{#if hideFinished || who !== 'all'}<span class="on-dot" aria-hidden="true"></span><span class="sr-only">, some on</span>{/if}</button
	>
	<div class="seg list-toggle" role="group" aria-label="Show the schedule as">
		<button type="button" class="btn quiet choice" aria-pressed={!listForced} onclick={() => (listForced = false)}>Timeline</button>
		<button type="button" class="btn quiet choice" aria-pressed={listForced} onclick={() => (listForced = true)}><Icon path={LIST} size={18} /> List</button>
	</div>
	<button type="button" class="btn quiet legend-wide" aria-label="Legend" aria-expanded={legendOpen} aria-controls="schedule-legend" onclick={() => (legendOpen = !legendOpen)} data-testid="legend-toggle"><Icon path={INFO} /> Legend</button>
	<div class="filters" class:open={filtersOpen} id="schedule-filters">
	{#if effectiveMode === 'person'}
		<div class="zoom">
			<span aria-hidden="true">Show</span>
			<div class="zoom-select">
				<Select
					id="who-select"
					label="Show people"
					value={who}
					onValueChange={(v) => (who = v as Who)}
					options={(Object.keys(WHO_LABEL) as Who[]).map((w) => ({ value: w, label: WHO_LABEL[w] }))}
				/>
			</div>
		</div>
	{/if}
	<label class="check">
		<input type="checkbox" checked={hideFinished} onchange={(e) => setHideFinished(e.currentTarget.checked)} />
		Hide finished
	</label>
	<button type="button" class="btn quiet legend-phone" aria-label="Legend" aria-expanded={legendOpen} aria-controls="schedule-legend" onclick={() => (legendOpen = !legendOpen)}><Icon path={INFO} /> Legend</button>
	</div>
	{#if store.loading}<span class="muted small" role="status">Loading…</span>{/if}
</div>
{#if store.error}<p class="error" role="alert">{store.error}</p>{/if}
{#if !schedule.can_edit}
	<p class="muted small">You can look at the schedule but not change it here.</p>
{/if}

{#if legendOpen}
	<div id="schedule-legend"><Legend holidays={schedule.holidays} /></div>
{/if}

{#if clashes.length > 0}
	<!-- One row per person (review 4.2: a person was listed once per period); each period keeps
	     its own Reassign. -->
	<ul class="clashes" aria-label="Double-bookings" data-testid="clash-list">
		{#each showAllClashes ? clashPeople : clashPeople.slice(0, 3) as g (g.person)}
			<li class="clash" data-testid="clash-row">
				<span class="who">{g.person}<span class="brief">{' '}is double-booked</span></span>
				<span class="what"
					>{g.clashes.map((c) => `${c.jobs.length} at once, ${formatRange(c.start, c.end)}`).join('; ')}<span class="jobs">{g.clashes.map(jobNames).join('; ')}</span></span
				>
				<span class="fixes">
					{#each g.clashes as c (c.key)}
						<button type="button" class="btn quiet small" aria-label="Reassign {formatRange(c.start, c.end)}: {c.person}, {c.jobs.length} at once" onclick={() => resolveClash(c)}
							>Reassign{#if g.clashes.length > 1}<span class="range">{formatRange(c.start, c.end)}</span>{/if}</button
						>
					{/each}
				</span>
			</li>
		{/each}
		{#if clashPeople.length > 3 && !showAllClashes}
			<li><button type="button" class="btn quiet small" onclick={() => (showAllClashes = true)}>{clashPeople.length - 3} more</button></li>
		{/if}
	</ul>
{/if}

<div class="views">
		{#if !listForced}
			<div class="timeline-only">
				{#if trayCount > 0}
					<p class="fold-line tray-line" class:drop={drag.target?.kind === 'tray' && !trayOpen} data-tray-drop={trayOpen ? undefined : ''} data-testid="tray-line">
						<span class="fold-name">Unassigned: {trayCount}</span>
						<span aria-hidden="true">·</span>
						<button type="button" class="btn text" aria-expanded={trayOpen} aria-controls="schedule-tray" aria-label="{trayOpen ? 'Hide' : 'Show'} the {trayCount} unassigned {trayCount === 1 ? 'job' : 'jobs'}" onclick={() => (trayOpen = !trayOpen)} data-testid="tray-toggle"
							>{trayOpen ? 'Hide' : 'Show'}</button
						>
					</p>
				{/if}
				{#if trayOpen}
					<div id="schedule-tray" class="tray-open">
						<UnassignedTray
							groups={layout.tray}
							onopen={openBar}
							drag={canDrag && fine ? drag : undefined}
							personView={effectiveMode === 'person'}
						/>
					</div>
				{/if}
				<Timeline
					bind:this={timeline}
					data={schedule}
					rows={shownRows}
					{zoom}
					{canvasStartN}
					{canvasDays}
					{startN}
					{projectInfo}
					{names}
					onvisible={(first, last) => store.ensure(first, last)}
					onfirstday={(d) => (firstDay = d)}
					onopen={openBar}
					onclash={(person, start) => {
						const c = clashes.find((x) => x.personId === person && x.start === start);
						if (c) openClash(c);
					}}
					drag={canDrag && fine ? drag : undefined}
					saving={flow.saving}
				/>
				{#if idleCount > 0 && idleCount < layout.rows.length}
					<!-- Drawn as the Unassigned fold is: "<what> · Show", in label size (round 5, ui S3). -->
					<p class="fold-line idle" data-testid="idle-line">
						<span class="fold-name">{idleCount} with nothing planned</span>
						<span aria-hidden="true">·</span>
						<button type="button" class="btn text" aria-expanded={showIdle} aria-label="{showIdle ? 'Hide' : 'Show'} the {idleCount} with nothing planned" onclick={() => (showIdle = !showIdle)} data-testid="idle-toggle"
							>{showIdle ? 'Hide' : 'Show'}</button
						>
					</p>
				{/if}
			</div>
		{/if}
		{#if listForced || narrow}
			<div class="list-only" class:forced={listForced}>
				<ScheduleList
					rows={shownRows}
					tray={layout.tray}
					from={listFrom}
					weekdays={schedule.weekdays}
					holidays={schedule.holidays}
					loading={store.loading}
					onpage={pageList}
					onopen={openBar}
					mode={effectiveMode}
					{names}
				/>
			</div>
		{/if}
</div>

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
{#if clashShown}
	{#key clashShown.key}
		<ClashPicker bind:open={clashOpen} clash={clashShown} {flow} free={freeFor} />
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
	.controls {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		margin-bottom: var(--space-3);
	}
	/* Text buttons at the default size; an icon button keeps the icon size (32, 44 on touch: 4.1). */
	.controls .btn:not(.icon) {
		min-height: var(--hit);
	}
	.nav {
		display: inline-flex;
		gap: var(--space-2);
	}
	/* From 768 px the filters stand in the toolbar row as they always did. */
	.filters {
		display: contents;
	}
	.filters-toggle,
	.legend-phone,
	.clash .brief {
		display: none;
	}
	.fold-line.idle {
		margin: var(--space-2) 0 0;
	}
	/* A filter is on: a dot on the phone's "Filters". In a Windows contrast theme the dot keeps a
	   system colour (a background is dropped there, round 4, ux 4). */
	.on-dot {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	@media (forced-colors: active) {
		.on-dot {
			background: CanvasText;
			forced-color-adjust: none;
		}
	}
	/* The two folds: the Unassigned tray, one line above the timeline (round 4, ui 9), and the people
	   with nothing planned, under it. Each reads "<what> · Show" in label size (round 5, ui S3). */
	.fold-line {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0 0 var(--space-3);
		font: var(--t-label);
		color: var(--text-2);
	}
	.fold-line .fold-name {
		color: var(--text-strong);
		font-weight: 600;
	}
	.fold-line .btn.text {
		font: var(--t-label);
	}
	.tray-line.drop {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	/* Open, the line above already names the tray: its own heading stays for screen readers. */
	.tray-open :global(#tray-heading) {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	.clashes {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
		display: grid;
		gap: 0;
	}
	.clash {
		display: grid;
		grid-template-columns: minmax(6rem, 10rem) minmax(0, 1fr) auto;
		gap: var(--space-3);
		align-items: center;
		min-height: var(--hit);
		padding: var(--space-1) var(--space-2);
		border-bottom: 1px solid var(--border);
		color: var(--text);
		font: var(--t-body);
	}
	.clash .jobs {
		display: block;
		font: var(--t-label);
		color: var(--text-2);
	}
	.seg {
		display: inline-flex;
	}
	.seg .btn:first-child {
		border-top-right-radius: 0;
		border-bottom-right-radius: 0;
	}
	.seg .btn:last-child {
		border-top-left-radius: 0;
		border-bottom-left-radius: 0;
		margin-left: -1px;
	}
	.fixes {
		display: inline-flex;
		flex-wrap: wrap;
		justify-content: end;
		gap: var(--space-2);
	}
	.clash .who {
		color: var(--text-strong);
		font-weight: 600;
	}
	.zoom {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
		white-space: nowrap;
	}
	.zoom-select {
		width: 9rem;
	}
	p.small,
	span.small {
		font-size: 13px;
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
		/* Round 3, ui 9: about 770 px of controls stood before the first item. Now: the view switch
		   and "Filters" on one line (Show, Hide finished and Legend open under it), and each
		   double-booked person on one line, "Meera is double-booked · Reassign" (the first period;
		   the next one comes up once it is fixed, and the list's items say "Double-booked"). */
		.filters-toggle {
			display: inline-flex;
		}
		/* The view switch and "Filters" share one line at 360 px and up. */
		.rows-seg .btn,
		.filters-toggle {
			padding-inline: var(--space-2);
		}
		.controls {
			column-gap: var(--space-2);
		}
		.filters {
			display: none;
			flex: 1 1 100%;
			flex-wrap: wrap;
			align-items: center;
			gap: var(--space-2) var(--space-4);
		}
		.filters.open {
			display: flex;
		}
		.legend-phone {
			display: inline-flex;
		}
		.legend-wide {
			display: none;
		}
		.controls {
			margin-bottom: var(--space-2);
		}
		.clashes {
			margin-bottom: var(--space-2);
		}
		.clash {
			grid-template-columns: minmax(0, 1fr) auto;
			gap: var(--space-3);
			padding: var(--space-1) 0;
		}
		.clash .what,
		.clash .range,
		.fixes .btn:not(:first-child) {
			display: none;
		}
		.clash .brief {
			display: inline;
			font-weight: 400;
		}
		.fixes {
			flex-wrap: nowrap;
		}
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
