<!--
	The whole plan as one table of fields, saved once: names, kinds, dates, people, order, adding and
	removing. A refused row is marked with the server's own reason and nothing is saved. It opens from
	"Edit the plan" and gives way to the normal rows again.
-->
<script lang="ts">
	import { personHint } from '$lib/project/person-hint';
	import { onMount, tick, untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { codeText } from '$lib/admin/errors';
	import { sendJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import { askAccessEnds } from '$lib/project/access-ends';
	import type { Person, StudioMilestone } from '$lib/project/types';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { moveEntries } from '$lib/ui/menu-order';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { Option } from '$lib/ui/types';
	import { addRow, fromMilestones, isDirty, pastAgreed, payloadOf, shownToClient, type TableRow } from './plan-table';
	import { askPlanChange } from './plan-change';

	let { projectId, milestones, people, canAssign, planStatus, byDate = false, onclose, onlater }: {
		projectId: string;
		milestones: StudioMilestone[];
		people: Person[];
		canAssign: boolean;
		planStatus: string;
		/** UX D4: the plan follows start dates (Final delivery last): rows are not moved by hand here. */
		byDate?: boolean;
		onclose: () => void;
		/** An end chosen after the date agreed with the client: the page asks the client for it. */
		onlater?: (milestoneId: string, to: string) => void;
	} = $props();

	const mutator = useMutator();
	// A copy from the moment it opened: a colleague's change meanwhile is refused by the server
	// (`plan_changed`, `milestone_changed`), never overwritten.
	const before = untrack(() => $state.snapshot(milestones) as StudioMilestone[]);
	let rows = $state<TableRow[]>(fromMilestones(before));
	let removed = $state<string[]>([]);
	let message = $state('');
	let badRow = $state(-1);
	let all = $state('');
	const dirty = $derived(isDirty(rows, removed, before));

	function move(i: number, by: -1 | 1) {
		const next = [...rows];
		[next[i], next[i + by]] = [next[i + by], next[i]];
		rows = next;
	}
	function drop(i: number) {
		const r = rows[i];
		if (r.id) removed = [...removed, r.id];
		rows = rows.filter((_, j) => j !== i);
	}
	async function add() {
		rows = addRow(rows);
		await tick();
		document.querySelector<HTMLElement>(`[data-row="${rows.findLastIndex((r) => !r.id)}"] input`)?.focus();
	}

	async function save(accept = false): Promise<void> {
		if (mutator.busy) return;
		message = '';
		badRow = -1;
		const missing = rows.findIndex((r) => !r.name.trim() || !r.start || !r.end);
		if (missing >= 0) {
			badRow = missing;
			message = `${rows[missing].name.trim() || `Row ${missing + 1}`} needs a name, a start and an end.`;
			return;
		}
		if (!dirty) return onclose();
		const gone = before.filter((m) => removed.includes(m.id));
		if (!accept) {
			if (gone.length > 0) {
				const ok = await confirmAction({
					title: gone.length === 1 ? `Remove “${gone[0].name}”?` : `Remove ${gone.length} milestones?`,
					items: gone.length === 1 ? undefined : gone.map((m) => m.name),
					body: gone.some((m) => (m.tasks ?? []).length > 0) ? "Their tasks are removed too. This can't be undone." : "This can't be undone.",
					confirmLabel: gone.length === 1 ? 'Remove milestone' : 'Remove milestones',
					danger: true
				});
				if (!ok) return;
			}
			if (!(await askPlanChange(planStatus, { what: 'table', ...shownToClient(rows, removed, before) }))) return;
		}
		const result = await mutator.run<{ ids: string[] }>(
			() => sendJson(fetch, 'PUT', `/api/projects/${projectId}/plan/table`, { ...payloadOf(rows, removed, before), accept_access_ends: accept || undefined }),
			{
				done: 'Plan saved.',
				messages: { plan_changed: 'Someone else changed the plan meanwhile. Close this, look at the plan, and make your changes again.' },
				// A colleague's save reloads the page under this table: the copy above stays as it was.
				onOk: () => onclose()
			}
		);
		if (result.status === 'ok') return;
		if (!accept && result.status === 'error' && result.code === 'access_ends') {
			if (await askAccessEnds(result)) return save(true);
			return;
		}
		const body =
			result.status === 'error' && result.res
				? ((await result.res.clone().json().catch(() => null)) as { error?: string; row?: number; milestone_id?: string } | null)
				: null;
		const name = body?.row !== undefined ? rows[body.row]?.name : gone.find((m) => m.id === body?.milestone_id)?.name;
		badRow = body?.row ?? -1;
		message = name && body?.error ? `${name}: ${codeText(body.error)}` : messageOf(result, { confirmed: true });
	}

	async function cancel() {
		if (dirty) {
			const ok = await confirmAction({
				title: 'Close without saving?',
				body: 'The plan stays as it was.',
				confirmLabel: 'Close without saving',
				cancelLabel: 'Keep editing',
				danger: true
			});
			if (!ok) return;
		}
		onclose();
	}
	// UX 13.2: the editor opens on its first field, so the keyboard and screen readers are in it.
	onMount(() => {
		document.querySelector<HTMLElement>('[data-testid="plan-table"] [data-row="0"] input')?.focus();
	});
	let leaving = false;
	beforeNavigate((nav) => {
		if (leaving || nav.shallow || !dirty) return;
		if (nav.willUnload || !nav.to) return nav.cancel();
		const to = nav.to.url;
		nav.cancel();
		void confirmAction({
			title: 'Leave without saving?',
			body: 'What you changed in the plan is not saved yet.',
			confirmLabel: 'Leave without saving',
			cancelLabel: 'Keep editing',
			danger: true
		}).then((ok) => {
			if (!ok) return;
			leaving = true;
			void goto(to);
		});
	});
	const locked = (r: TableRow) => before.find((m) => m.id === r.id)?.agreed_date;
	// The end each row stands on. A day after the agreed one is not kept here: the row goes back
	// to this and the page asks the client for the new date (as the row and the side panel do).
	const ends = new Map<string, string>();
	function endChosen(r: TableRow) {
		const stood = ends.get(r.key) ?? before.find((m) => m.id === r.id)?.planned_end ?? '';
		if (r.id && pastAgreed(r.end, locked(r))) {
			const to = r.end;
			r.end = stood;
			onlater?.(r.id, to);
			return;
		}
		ends.set(r.key, r.end);
		r.touched = true;
	}
	const hasDelivery = $derived(rows.some((r) => r.kind === 'delivery'));
	const kindOptions = (r: TableRow): Option[] => [
		{ value: 'review', label: 'Review' },
		{ value: 'internal', label: 'Internal' },
		...(r.kind === 'delivery' || !hasDelivery ? [{ value: 'delivery', label: 'Final delivery' }] : [])
	];
	const personChoices = (r: TableRow): Option[] => [
		{ value: '', label: 'Nobody' },
		...(r.people.length > 1 ? [{ value: 'several', label: peopleOf(r) }] : []),
		...people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined }))
	];
	const peopleOf = (r: TableRow) => people.filter((p) => r.people.includes(p.user_id)).map((p) => p.name).join(', ');
	const taskCount = (r: TableRow) => before.find((m) => m.id === r.id)?.tasks?.length ?? 0;
</script>

<form
	aria-label="Edit the plan"
	data-testid="plan-table"
	oninput={() => (message = '')}
	onsubmit={(e) => {
		e.preventDefault();
		void save();
	}}
	novalidate
>
	<div class="head" aria-hidden="true"><span>Name</span><span>Kind</span><span>Starts</span><span>Ends</span><span>People</span><span></span></div>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" aria-label="Milestones">
		{#each rows as r, i (r.key)}
			{@const name = r.name || `row ${i + 1}`}
			{@const day = locked(r)}
			<li data-row={i} class:bad={badRow === i}>
				<input class="input name" type="text" maxlength="120" aria-label="Name of {name}" aria-invalid={badRow === i ? 'true' : undefined} bind:value={r.name} />
				<div class="kind"><Select label="Kind of {name}" bind:value={r.kind} options={kindOptions(r)} disabled={!!day || (r.kind === 'delivery' && !!r.id)} /></div>
				<div class="from"><DatePicker label="{name} starts" bind:value={r.start} onValueChange={() => (r.touched = true)} /></div>
				<div class="to"><DatePicker label="{name} ends" bind:value={r.end} onValueChange={() => endChosen(r)} /></div>
				{#if taskCount(r) > 0}
					<span class="small who">Its tasks have people</span>
				{:else}
					<div class="who">
						<Select
							label="People on {name}"
							disabled={!canAssign}
							value={r.people.length > 1 ? 'several' : (r.people[0] ?? '')}
							options={personChoices(r)}
							onValueChange={(v) => {
								if (v !== 'several') r.people = v ? [v] : [];
							}}
						/>
					</div>
				{/if}
				<OverflowMenu
					label="More for {name}"
					items={[
						...(byDate ? [] : moveEntries(i, rows.length, (by) => move(i, by))),
						...(r.kind === 'delivery' && r.id
							? []
							: [{ label: day ? 'Agreed: ask the client to remove it' : 'Remove', danger: true, disabled: !!day, onselect: () => drop(i) }])
					]}
				/>
				{#if day}<p class="small note">Agreed: {rowDay(day)}</p>{/if}
			</li>
		{/each}
	</ul>
	{#if byDate}<p class="small" data-testid="plan-by-date">The milestones follow their start dates, Final delivery last: they sort themselves when you save.</p>{/if}
	<div class="tools">
		<button type="button" class="btn quiet small start" onclick={add}>Add milestone</button>
		{#if canAssign && people.length > 0}
			<label>
				<span class="small">Give all to</span>
				<Select
					bind:value={all}
					label="Give all to"
					placeholder="Choose"
					options={people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined }))}
					onValueChange={(v) => {
						if (!v) return;
						for (const r of rows) if (taskCount(r) === 0) r.people = [v];
						all = '';
					}}
				/>
			</label>
		{/if}
	</div>
	<FormMessage {message} />
	<div class="end" data-bottom-bar>
		<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Saving' : 'Save plan'}</button>
		<button type="button" class="btn quiet" onclick={cancel}>Cancel</button>
	</div>
</form>

<style>
	.head,
	li {
		display: grid;
		grid-template-columns: minmax(9rem, 1fr) 9rem 12rem 12rem 10rem var(--hit);
		align-items: center;
		gap: var(--space-2);
	}
	.head {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.bad {
		border-left: 2px solid var(--danger);
		padding-left: var(--space-2);
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.kind,
	.from,
	.to,
	.who {
		min-width: 0;
	}
	.note {
		grid-column: 1 / -1;
		margin: 0;
	}
	.tools,
	.end {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		margin: var(--space-3) 0;
	}
	.tools label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		white-space: nowrap;
	}
	/* The plan's action bar: kept in view at the foot, standing on the phone's bottom bar (and the
	   call strip: `--page-bottom`); toasts lift over it (`data-bottom-bar`). */
	.end {
		position: sticky;
		bottom: var(--page-bottom);
		z-index: var(--z-sticky);
		margin: 0;
		padding: var(--space-3) 0;
		background: var(--bg);
	}
	/* 400% zoom or a phone on its side: a stuck bar would eat the page (A11Y-3, as ActionBar). */
	@media (max-height: 479px) {
		.end {
			position: static;
		}
	}
	@media (max-width: 1023px) {
		.head {
			display: none;
		}
		li {
			grid-template-columns: 1fr 1fr var(--hit);
			padding: var(--space-4) 0;
		}
		.name {
			grid-column: 1 / 3;
		}
		.kind,
		.from {
			grid-column: 1;
		}
		.kind,
		.who {
			grid-row: 2;
		}
		.from,
		.to {
			grid-row: 3;
		}
		.who,
		.to {
			grid-column: 2 / 4;
		}
		li > :global(button) {
			grid-column: 3;
			grid-row: 1;
		}
	}
</style>
