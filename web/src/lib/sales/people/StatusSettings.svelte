<script lang="ts">
	/**
	 * Sales settings: the statuses and the six quick buttons (design §6.2, Part 2). One row per
	 * status; name and code, lane, "Needs a date", "Quick button" and "Hidden" are in a small edit
	 * panel, and the order is changed in the "…" menu. Owner: lane A.
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { moveEntries } from '$lib/ui/menu-order';
	import Select from '$lib/ui/Select.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import SettingsFoot from '../settings/SettingsFoot.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import { forgetStatuses, loadStatuses } from './statuses';
	import { MAX_QUICK, canMakeQuick, editable, move, problem, putBody, quickCount, type EditableStatus } from './status-settings';
	import { suggestCode, codeProblem } from './status-settings-code';
	import { addStatus, statusDetail } from './status-settings-delete';
	import type { Lane, StatusesResponse } from './types';

	const mutator = useMutator();
	let list = $state<EditableStatus[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let error = $state('');

	// The edit panel: a copy of one status (or a new one) until "Done".
	let panel = $state(false);
	let index = $state(-1); // -1 = a new status
	let draft = $state<EditableStatus>(blank());
	let codeTouched = $state(false);
	let panelError = $state('');

	function blank(): EditableStatus {
		return { code: '', label: '', lane: 'working', needs_follow_up: false, quick_button: false, hidden: false, builtin: false };
	}

	onMount(async () => {
		try {
			list = editable((await loadStatuses(fetch, true)).statuses);
			loaded = true;
		} catch {
			failed = true;
		}
	});

	const quick = $derived(quickCount(list));
	const issue = $derived(problem(list));
	const isNew = $derived(index < 0);
	const others = $derived(list.filter((_, i) => i !== index).map((s) => s.code));

	function openNew() {
		index = -1;
		draft = blank();
		codeTouched = false;
		panelError = '';
		panel = true;
	}

	function openEdit(i: number) {
		index = i;
		draft = { ...list[i] };
		panelError = '';
		panel = true;
	}

	function typeName(value: string) {
		draft.label = value;
		if (isNew && !codeTouched) draft.code = suggestCode(value, others);
	}

	function typeCode(value: string) {
		codeTouched = true;
		draft.code = value.toUpperCase().replace(/[^A-Z0-9_]/g, '').slice(0, 12);
	}

	function switchQuick(on: boolean) {
		if (on && !draft.quick_button && quickCount(list.filter((_, i) => i !== index)) >= MAX_QUICK) {
			panelError = PEOPLE_MESSAGES.too_many_quick_buttons;
			return;
		}
		panelError = '';
		draft.quick_button = on;
	}

	function done() {
		if (isNew) {
			const r = addStatus(list, { name: draft.label, code: draft.code, lane: draft.lane });
			if (!r.ok) {
				panelError = r.error;
				return;
			}
			const added = r.list.at(-1)!;
			added.needs_follow_up = draft.needs_follow_up;
			added.quick_button = draft.quick_button;
			added.hidden = draft.hidden;
			list = r.list;
		} else {
			if (!draft.label.trim()) {
				panelError = 'Every status needs a name.';
				return;
			}
			// The server keys a status by its code today, so an existing code is shown, not edited.
			const problemWithCode = codeProblem(draft.code, others);
			if (problemWithCode) {
				panelError = problemWithCode;
				return;
			}
			list[index] = { ...draft };
		}
		error = '';
		panel = false;
	}

	function menu(i: number) {
		return [
			{ label: 'Edit…', onselect: () => openEdit(i) },
			...moveEntries(i, list.length, (by) => (list = move(list, i, by)))
		];
	}

	async function save() {
		if (issue) {
			error = issue;
			return;
		}
		error = '';
		const r = await mutator.run(() => sendJson(fetch, 'PUT', '/api/sales/settings/statuses', putBody(list)), {
			done: 'Statuses saved',
			messages: PEOPLE_MESSAGES,
			onOk: (data) => {
				forgetStatuses();
				if (data) list = editable((data as StatusesResponse).statuses);
			}
		});
		if (r.status === 'error') error = r.message;
	}
</script>

<section class="statuses" aria-labelledby="statuses-h" data-testid="status-settings">
	<h2 id="statuses-h">Statuses</h2>
	<p class="help">Up to six statuses are quick buttons ({quick} of {MAX_QUICK} chosen). The statuses that come with the tool can be renamed and hidden, not deleted.</p>
	{#if failed}
		<p class="help">The statuses could not be loaded. Reload the page.</p>
	{:else if loaded}
		<List label="Statuses" count={list.length} hideLabel testid="status-list">
			{#snippet side()}<button type="button" class="btn quiet small" onclick={openNew} data-testid="new-status-add">Add a status</button>{/snippet}
			{#each list as s, i (s.code)}
				<ListRow name={s.label} detail={statusDetail(s)} menu={menu(i)} onopen={() => openEdit(i)} dense testid="status-row-{s.code}" />
			{/each}
		</List>
		{#if error}<FormMessage message={error} />{/if}
		<SettingsFoot>
			<button type="button" class="btn" aria-disabled={mutator.busy || !!issue} onclick={save} data-testid="statuses-save">Save</button>
		</SettingsFoot>
	{/if}
</section>

<Dialog bind:open={panel} title={isNew ? 'Add a status' : `Edit ${list[index]?.label ?? 'status'}`}>
	<FormMessage message={panelError} />
	<form class="ui-form panel" onsubmit={(e) => { e.preventDefault(); done(); }} novalidate>
		<Field label="Name">
			{#snippet children(a)}<input class="input" value={draft.label} maxlength="40" oninput={(e) => typeName(e.currentTarget.value)} {...a.input} data-testid="new-status-name" />{/snippet}
		</Field>
		<Field
			label="Code"
			width="date"
			hint={isNew ? 'Suggested from the name. 1 to 12 of A to Z, 0 to 9 and _.' : 'The code stays as it is for now.'}
		>
			{#snippet children(a)}<input class="input" value={draft.code} readonly={!isNew} oninput={(e) => typeCode(e.currentTarget.value)} {...a.input} data-testid="status-code" />{/snippet}
		</Field>
		{#if isNew}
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
		<label class="check"><input type="checkbox" class="switch" role="switch" checked={draft.quick_button} onchange={(e) => switchQuick(e.currentTarget.checked)} data-testid="quick-{draft.code}" /> Quick button</label>
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.hidden} /> Hidden</label>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (panel = false)}>Cancel</button>
			<button type="submit" class="btn" data-testid="status-panel-done">{isNew ? 'Add status' : 'Done'}</button>
		</div>
	</form>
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
