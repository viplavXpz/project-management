<script lang="ts">
	/**
	 * Sales settings: the statuses and the six quick buttons (design §6.2). Rename, reorder, hide,
	 * say which need a follow-up date, choose up to six quick buttons, add one of your own. The
	 * built-in ones are hidden, never deleted. Owner: lane A.
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import { forgetStatuses, loadStatuses } from './statuses';
	import {
		MAX_QUICK,
		add,
		canMakeQuick,
		editable,
		move,
		problem,
		putBody,
		quickCount,
		type EditableStatus
	} from './status-settings';
	import type { Lane, StatusesResponse } from './types';

	const mutator = useMutator();
	let list = $state<EditableStatus[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let error = $state('');
	let newName = $state('');
	let newLane = $state<Lane>('working');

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

	function toggleQuick(s: EditableStatus, on: boolean) {
		if (on && !canMakeQuick(list, s.code)) {
			error = PEOPLE_MESSAGES.too_many_quick_buttons;
			return;
		}
		error = '';
		s.quick_button = on;
	}

	function addOne() {
		const r = add(list, newName, newLane);
		if (!r.ok) {
			error = r.error === 'taken' ? 'There is already a status with that name.' : 'Give the new status a name of up to 40 characters.';
			return;
		}
		error = '';
		list = r.list;
		newName = '';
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
	<p class="help">Up to six statuses are quick buttons ({quick} of {MAX_QUICK} chosen). Statuses that come with the tool can be hidden, not deleted.</p>
	{#if failed}
		<p class="help">The statuses could not be loaded. Reload the page.</p>
	{:else if loaded}
		<ol class="rows">
			{#each list as s, i (s.code)}
				<li class="row" data-testid="status-row-{s.code}">
					<span class="code">{s.code}</span>
					<input class="input label" aria-label="Name of {s.code}" bind:value={s.label} maxlength="40" />
					<label class="check"><input type="checkbox" bind:checked={s.needs_follow_up} /> Needs a date</label>
					<label class="check"
						><input type="checkbox" checked={s.quick_button} onchange={(e) => toggleQuick(s, e.currentTarget.checked)} data-testid="quick-{s.code}" /> Quick button</label
					>
					<label class="check"><input type="checkbox" bind:checked={s.hidden} /> Hidden</label>
					<span class="move">
						<button type="button" class="btn quiet" aria-label="Move {s.code} up" disabled={i === 0} onclick={() => (list = move(list, i, -1))}>Up</button>
						<button type="button" class="btn quiet" aria-label="Move {s.code} down" disabled={i === list.length - 1} onclick={() => (list = move(list, i, 1))}>Down</button>
					</span>
				</li>
			{/each}
		</ol>
		<div class="new">
			<input class="input" placeholder="New status name" aria-label="New status name" bind:value={newName} maxlength="40" data-testid="new-status-name" />
			<div class="lane">
				<Select
					label="Lane of the new status"
					value={newLane}
					options={[
						{ value: 'working', label: 'Working' },
						{ value: 'meeting', label: 'Meeting' },
						{ value: 'closed', label: 'Closed' }
					]}
					onValueChange={(v) => (newLane = v as Lane)}
				/>
			</div>
			<button type="button" class="btn quiet" onclick={addOne} data-testid="new-status-add">Add status</button>
		</div>
		{#if error}<FormMessage message={error} />{/if}
		<div class="actions">
			<button type="button" class="btn" aria-disabled={mutator.busy || !!issue} onclick={save} data-testid="statuses-save">Save statuses</button>
		</div>
	{/if}
</section>

<style>
	.statuses {
		margin-bottom: var(--space-8, var(--space-6));
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-strong);
	}
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.rows {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
		align-items: center;
		padding: var(--space-2) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.row:last-child {
		border-bottom: 0;
	}
	.code {
		min-width: 6rem;
		font: var(--t-strong);
	}
	.label {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.check {
		display: inline-flex;
		gap: var(--space-2);
		align-items: center;
		white-space: nowrap;
	}
	.new {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
	.new input {
		flex: 1 1 14rem;
	}
	.lane {
		min-width: 9rem;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
	}
</style>
