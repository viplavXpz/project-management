<script lang="ts">
	/**
	 * Sales settings: the statuses and the six quick buttons (design §6.2, Part 2). A list saved in
	 * place: each change is its own request. Name, code, stage, "Needs a date", "Quick button" and
	 * "Hidden" are in a small edit panel, the order and Delete are in the "…" menu. The server says
	 * which statuses are the tool's own (never deleted) and how many people are on each.
	 */
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { moveEntries } from '$lib/ui/menu-order';
	import Select from '$lib/ui/Select.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { forgetStatuses } from './statuses';
	import { codeProblem, suggestCode } from './status-settings-code';
	import {
		MAX_QUICK,
		STATUS_MESSAGES,
		createBody,
		deletePlan,
		laneChangeAsk,
		patchBody,
		groupStatuses,
		quickAddWhy,
		quickButtons,
		statusFlags,
		type StatusDraft,
		type StatusRow
	} from './status-settings-delete';
	import type { Lane } from './types';

	const mutator = useMutator();
	let list = $state<StatusRow[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let error = $state('');

	// The edit panel: a copy of one status (or a new one) until "Done".
	let panel = $state(false);
	let editing = $state<StatusRow | null>(null); // null = a new status
	let draft = $state<StatusDraft>(blank());
	let codeTouched = $state(false);
	let panelError = $state('');

	// Delete: asks where the people go when some are on the status.
	let removing = $state<StatusRow | null>(null);
	let removeOpen = $state(false);
	let moveTo = $state('');
	let removeError = $state('');

	function blank(): StatusDraft {
		return { label: '', short_code: '', lane: 'working', needs_follow_up: false, quick_button: false, hidden: false };
	}

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/statuses');
			if (!res.ok) throw new Error(String(res.status));
			list = ((await res.json()) as { statuses: StatusRow[] }).statuses;
			loaded = true;
		} catch {
			failed = true;
		}
	}
	onMount(load);

	const quickList = $derived(quickButtons(list));
	const quick = $derived(quickList.length);
	const groups = $derived(groupStatuses(list));
	const addable = $derived(list.filter((s) => !s.quick_button && !s.hidden).map((s) => ({ value: s.code, label: s.label })));
	let addQuick = $state('');

	/** Turns a quick button on or off from the block at the top (its own request, as everything here). */
	async function setQuick(s: StatusRow, on: boolean) {
		error = '';
		const r = await write(() => sendJson(fetch, 'PATCH', `/api/sales/settings/statuses/${s.code}`, { quick_button: on }), on ? `${s.label} is a quick button` : `${s.label} is no longer a quick button`, () => {});
		if (r.status === 'error') error = r.message;
	}
	const isNew = $derived(editing === null);
	const others = $derived(list.filter((s) => s !== editing).map((s) => s.short_code));
	const plan = $derived(removing ? deletePlan(list, removing.code) : null);

	async function write<T extends { statuses: StatusRow[] }>(call: () => Promise<Response>, done: string, onOk: () => void) {
		const r = await mutator.run<T>(call, {
			done,
			invalidate: false,
			messages: STATUS_MESSAGES,
			onOk: (data) => {
				forgetStatuses();
				if (data) list = data.statuses;
				onOk();
			}
		});
		return r;
	}

	// Lane E hook-up (1.1): the status dialog asks before Escape or Back throws away a change.
	let openedAs = $state('');
	const draftDirty = $derived(panel && JSON.stringify($state.snapshot(draft)) !== openedAs);

	function openNew() {
		editing = null;
		draft = blank();
		openedAs = JSON.stringify(draft);
		codeTouched = false;
		panelError = '';
		panel = true;
	}

	function openEdit(s: StatusRow) {
		editing = s;
		draft = { label: s.label, short_code: s.short_code, lane: s.lane, needs_follow_up: s.needs_follow_up, quick_button: s.quick_button, hidden: s.hidden };
		openedAs = JSON.stringify(draft);
		panelError = '';
		panel = true;
	}

	function typeName(value: string) {
		draft.label = value;
		if (isNew && !codeTouched) draft.short_code = suggestCode(value, others);
	}

	function typeCode(value: string) {
		codeTouched = true;
		draft.short_code = value.toUpperCase().replace(/[^A-Z0-9_]/g, '').slice(0, 12);
	}

	function switchQuick(on: boolean) {
		if (on && !draft.quick_button && list.filter((s) => s !== editing && s.quick_button).length >= MAX_QUICK) {
			panelError = STATUS_MESSAGES.too_many_quick_buttons;
			return;
		}
		panelError = '';
		draft.quick_button = on;
	}

	async function done() {
		panelError = '';
		const bad = codeProblem(draft.short_code, others);
		if (bad) {
			panelError = bad;
			return;
		}
		if (editing) {
			const ask = laneChangeAsk(editing, draft.lane);
			if (ask && !(await confirmAction(ask))) return;
		}
		const r = editing
			? await write(() => sendJson(fetch, 'PATCH', `/api/sales/settings/statuses/${editing!.code}`, patchBody(editing!, draft)), 'Status saved', () => (panel = false))
			: await write(() => sendJson(fetch, 'POST', '/api/sales/settings/statuses', createBody(draft)), 'Status added', () => (panel = false));
		if (r.status === 'error') panelError = await serverMessage(r);
	}

	/** The server's own sentence when it sent one (a lane change it refuses), else ours. */
	async function serverMessage(r: { message: string; res: Response | null }): Promise<string> {
		try {
			const body = await r.res?.clone().json();
			if (r.res?.status === 422 && typeof body?.message === 'string' && body.message) return body.message;
		} catch {
			/* not JSON: ours */
		}
		return r.message;
	}

	async function shift(s: StatusRow, by: -1 | 1) {
		error = '';
		const r = await write(() => sendJson(fetch, 'PATCH', `/api/sales/settings/statuses/${s.code}`, { move: by < 0 ? 'up' : 'down' }), 'Order saved', () => {});
		if (r.status === 'error') error = r.message;
	}

	function askRemove(s: StatusRow) {
		removing = s;
		moveTo = '';
		removeError = '';
		removeOpen = true;
	}

	async function remove() {
		if (!removing || !plan || plan.kind === 'refused') return;
		if (plan.kind === 'move' && !moveTo) {
			removeError = STATUS_MESSAGES.move_to_required;
			return;
		}
		const body = plan.kind === 'move' ? { move_to: moveTo } : undefined;
		const name = removing.label;
		const r = await write(() => sendJson(fetch, 'DELETE', `/api/sales/settings/statuses/${removing!.code}`, body), `${name} deleted`, () => (removeOpen = false));
		if (r.status === 'error') removeError = r.message;
	}

	function menu(s: StatusRow, i: number) {
		return [
			{ label: 'Edit…', onselect: () => openEdit(s) },
			...moveEntries(i, list.length, (by) => void shift(s, by)),
			...(s.deletable ? [{ type: 'separator' as const }, { label: 'Delete…', danger: true, onselect: () => askRemove(s) }] : [])
		];
	}
</script>

<section class="statuses" aria-label="Statuses" data-testid="status-settings">
	<p class="help">Names and short codes are your team's own words: change them freely. The short code is the status's tag in tables. The statuses the tool sets itself are marked “Built in”: they can be renamed, re-coded and hidden, not deleted.</p>
	{#if failed}
		<p class="help">The statuses could not be loaded. Reload the page.</p>
	{:else if loaded}
		<section class="quick" aria-labelledby="quick-h" data-testid="quick-buttons">
			<h2 id="quick-h" class="h">Quick buttons after a call <span class="count">{quick} of {MAX_QUICK}</span></h2>
			<p class="help">The six buttons a rep sees after a call, in this order. The order follows the list below.</p>
			<ol class="chips" aria-label="Quick buttons in order">
				{#each quickList as s, k (s.code)}
					<li class="chip"><span class="num">{k + 1}</span> {s.label}<button type="button" class="x" aria-label="Remove {s.label} from the quick buttons" onclick={() => void setQuick(s, false)}>×</button></li>
				{:else}
					<li class="help">No quick buttons yet.</li>
				{/each}
			</ol>
			<div class="add">
				<div class="addpick">
					<Select label="Add a quick button" value={addQuick} placeholder="Add a quick button…" options={addable} disabled={quick >= MAX_QUICK} describedBy={quickAddWhy(quick) ? 'quick-why' : undefined} onValueChange={(v) => { addQuick = ''; const s = list.find((x) => x.code === v); if (s) void setQuick(s, true); }} testid="quick-add" />
				</div>
				{#if quickAddWhy(quick)}<span class="help" id="quick-why">{quickAddWhy(quick)}</span>{/if}
			</div>
		</section>
		{#snippet block(label: string, group: StatusRow[])}
			<List label={label} count={group.length} columns={{ name: 'Name', detail: 'About', date: 'Short code', menu: true, dateWidth: '7rem' }} testid="status-list-{label === 'Active' ? 'active' : 'closed'}">
				{#snippet side()}{#if label === 'Active'}<button type="button" class="btn quiet small" onclick={openNew} data-testid="new-status-add">Add a status</button>{/if}{/snippet}
				{#each group as s (s.code)}
					<!-- Lane E (13.4): the row is the list item itself, so the list is heard as a list. -->
					<ListRow name={s.label} detail={statusFlags(s)} date={s.short_code} dateWidth="7rem" menu={menu(s, list.indexOf(s))} onopen={() => openEdit(s)} dense dim={s.hidden} testid="status-row-{s.code}" />
				{/each}
			</List>
		{/snippet}
		{@render block('Active', groups.active)}
		{@render block('Closed or dead ends', groups.closed)}
		{#if error}<FormMessage message={error} />{/if}
	{/if}
</section>

<Dialog bind:open={panel} title={editing ? `Edit ${editing.label}` : 'Add a status'} dirty={draftDirty}>
	<FormMessage message={panelError} />
	<form class="ui-form panel" onsubmit={(e) => { e.preventDefault(); void done(); }} novalidate>
		<Field label="Name">
			{#snippet children(a)}<input class="input" value={draft.label} maxlength="40" oninput={(e) => typeName(e.currentTarget.value)} {...a.input} data-testid="new-status-name" />{/snippet}
		</Field>
		<Field
			label="Code"
			width="date"
			hint="1 to 12 of A to Z, 0 to 9 and _, not used by another status.{isNew ? ' Suggested from the name.' : ' Changing it changes it everywhere it is shown.'}"
		>
			{#snippet children(a)}<input class="input" value={draft.short_code} oninput={(e) => typeCode(e.currentTarget.value)} {...a.input} data-testid="status-code" />{/snippet}
		</Field>
		{#if isNew || (editing && !editing.system)}
			<Field label="Stage" width="date">
				{#snippet children(a)}
					<Select
						value={draft.lane}
						options={[
							{ value: 'working', label: 'Working' },
							{ value: 'meeting', label: 'Meeting' },
							{ value: 'closed', label: 'Closed' }
						]}
						onValueChange={(v) => (draft.lane = v as Lane)}
						{...a.kit}
					/>
				{/snippet}
			</Field>
		{/if}
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.needs_follow_up} /> Needs a date</label>
		<label class="check"><input type="checkbox" class="switch" role="switch" checked={draft.quick_button} onchange={(e) => switchQuick(e.currentTarget.checked)} data-testid="status-quick" /> Quick button</label>
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.hidden} /> Hidden</label>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (panel = false)}>Cancel</button>
			<button type="submit" class="btn" data-testid="status-panel-done">{isNew ? 'Add status' : 'Done'}</button>
		</div>
	</form>
</Dialog>

<Dialog bind:open={removeOpen} title={removing ? `Delete ${removing.label}?` : 'Delete status'} description={plan?.kind === 'move' ? undefined : 'It cannot be undone.'}>
	<FormMessage message={removeError} />
	{#if plan?.kind === 'move'}
		<Field label={plan.title} width="full">
			{#snippet children(a)}<Select bind:value={moveTo} options={plan.targets} placeholder="Choose a status" {...a.kit} testid="status-move-to" />{/snippet}
		</Field>
	{/if}
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (removeOpen = false)}>Cancel</button>
		<button type="button" class="btn danger" onclick={remove} data-testid="status-delete-confirm">{plan?.kind === 'move' ? 'Move them and delete' : 'Delete'}</button>
	</div>
</Dialog>

<style>
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.h {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.count {
		margin-left: var(--space-2);
		color: var(--text-2);
		font: var(--t-label);
	}
	.quick {
		display: grid;
		gap: var(--space-2);
		margin-bottom: var(--space-5);
	}
	.quick .help {
		margin: 0;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-1) 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		color: var(--text-strong);
	}
	.num {
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
	/* An icon-sized target: 32, 44 on touch (review 4.4). */
	.x {
		min-width: var(--hit-icon);
		min-height: var(--hit-icon);
		border: 0;
		border-radius: var(--radius-round);
		background: none;
		color: var(--text-2);
		cursor: pointer;
	}
	.x:focus-visible {
		outline: 2px solid var(--focus);
	}
	.add {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.addpick {
		min-width: 14rem;
	}
	/* A hidden status is dimmed (ListRow's `dim`), and says "Hidden" in words too. */
	.panel {
		display: grid;
		gap: var(--space-3);
	}
</style>
