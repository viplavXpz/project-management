<script lang="ts">
	/**
	 * Sales settings: the statuses and the six quick buttons (design §6.2, Part 2). A list saved in
	 * place: each change is its own request. Name, code, lane, "Needs a date", "Quick button" and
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
		statusDetail,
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

	const quick = $derived(list.filter((s) => s.quick_button).length);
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

	function openNew() {
		editing = null;
		draft = blank();
		codeTouched = false;
		panelError = '';
		panel = true;
	}

	function openEdit(s: StatusRow) {
		editing = s;
		draft = { label: s.label, short_code: s.short_code, lane: s.lane, needs_follow_up: s.needs_follow_up, quick_button: s.quick_button, hidden: s.hidden };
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

<section class="statuses" aria-labelledby="statuses-h" data-testid="status-settings">
	<h2 id="statuses-h">Statuses</h2>
	<p class="help">Up to six statuses are quick buttons ({quick} of {MAX_QUICK} chosen). Every change is saved at once. The statuses the tool sets itself can be renamed, re-coded and hidden, not deleted.</p>
	{#if failed}
		<p class="help">The statuses could not be loaded. Reload the page.</p>
	{:else if loaded}
		<List label="Statuses" count={list.length} hideLabel testid="status-list">
			{#snippet side()}<button type="button" class="btn quiet small" onclick={openNew} data-testid="new-status-add">Add a status</button>{/snippet}
			{#each list as s, i (s.code)}
				<ListRow name={s.label} detail={statusDetail(s)} menu={menu(s, i)} onopen={() => openEdit(s)} dense testid="status-row-{s.code}" />
			{/each}
		</List>
		{#if error}<FormMessage message={error} />{/if}
	{/if}
</section>

<Dialog bind:open={panel} title={editing ? `Edit ${editing.label}` : 'Add a status'}>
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
			<Field label="Lane" width="date">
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
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
	}
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.panel {
		display: grid;
		gap: var(--space-3);
	}
</style>
