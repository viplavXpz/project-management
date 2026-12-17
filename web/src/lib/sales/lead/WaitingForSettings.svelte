<script lang="ts">
	/**
	 * Settings > Sales > Waiting for: what a next action can be waiting for ("Their budget", "A
	 * reply from their boss"). Edited as a list like Statuses (UX review 7.10): a row each, Add,
	 * Rename, Move up / down and Remove in the row's menu. A list page (ruling 1.2): every change
	 * saves at once and a toast says so, with Undo.
	 *
	 * The reasons for closing a lead are gone from here (owner's decision D3, 15 Dec): closing
	 * picks a closed status, and that status is the reason.
	 */
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { moveEntries } from '$lib/ui/menu-order';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { SETTINGS_MESSAGES } from './settings';

	type Settings = components['schemas']['LeadSettings'] & { waiting_for?: string[] };

	const MAX = 20;
	const MAX_CHARS = 60;

	let board = $state<Settings['board'] | null>(null);
	let items = $state<string[]>([]);
	let failed = $state(false);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/settings/lead');
			if (!res.ok) {
				failed = true;
				return;
			}
			const s = (await res.json()) as Settings;
			board = s.board;
			items = s.waiting_for ?? [];
		} catch {
			failed = true;
		}
	}

	$effect(() => {
		void load();
	});

	/** Saves the whole list (the server keeps it as one setting); the toast offers Undo. */
	async function put(next: string[], done: string): Promise<boolean> {
		if (!board) return false;
		const before = [...items];
		const send = (list: string[]) => sendJson(fetch, 'PUT', '/api/sales/settings/lead', { board, waiting_for: list });
		const result = await mutator.run<Settings>(() => send(next), {
			done,
			invalidate: false,
			messages: SETTINGS_MESSAGES,
			undo: async () => {
				const res = await send(before);
				await load();
				return res;
			},
			onOk: (data) => {
				items = data?.waiting_for ?? next;
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
		return result.status !== 'error';
	}

	function shift(i: number, by: -1 | 1) {
		const next = [...items];
		const [x] = next.splice(i, 1);
		next.splice(i + by, 0, x);
		void put(next, 'Order saved');
	}

	async function remove(i: number) {
		if (items.length <= 1) {
			message = 'Keep at least one. Add another before removing this one.';
			attempt++;
			return;
		}
		const name = items[i];
		await put(items.filter((_, j) => j !== i), `${name} removed`);
	}

	// Add or rename: one small dialog.
	let editing = $state<number | null>(null);
	let open = $state(false);
	let draft = $state('');
	let draftError = $state('');
	function openAdd() {
		editing = null;
		draft = '';
		draftError = '';
		open = true;
	}
	function openRename(i: number) {
		editing = i;
		draft = items[i];
		draftError = '';
		open = true;
	}
	async function save(e: SubmitEvent) {
		e.preventDefault();
		const text = draft.trim();
		if (!text) return void (draftError = 'Type a few words.');
		if (text.length > MAX_CHARS) return void (draftError = `Up to ${MAX_CHARS} characters.`);
		const same = items.findIndex((x) => x.toLowerCase() === text.toLowerCase());
		if (same >= 0 && same !== editing) return void (draftError = 'That one is already in the list.');
		const next = editing === null ? [...items, text] : items.map((x, j) => (j === editing ? text : x));
		if (await put(next, editing === null ? `${text} added` : 'Saved')) open = false;
	}

	const menu = (i: number) => [
		{ label: 'Rename…', onselect: () => openRename(i) },
		...moveEntries(i, items.length, (by) => shift(i, by)),
		{ type: 'separator' as const },
		{ label: 'Remove', danger: true, onselect: () => void remove(i) }
	];
</script>

<section aria-label="Waiting for" data-testid="waiting-for-settings">
	{#if failed}
		<p class="muted">This list could not be loaded. Reload the page.</p>
	{:else if board}
		<FormMessage {message} {attempt} />
		<List label="What a next action can wait for" count={items.length} testid="waiting-for-list">
			{#snippet side()}
				<button type="button" class="btn quiet small" aria-disabled={items.length >= MAX ? 'true' : undefined} onclick={() => items.length < MAX && openAdd()} data-testid="waiting-for-add">Add</button>
			{/snippet}
			{#snippet empty()}<EmptyState line="Nothing yet. Add what a rep may be waiting for, such as their budget." />{/snippet}
			{#each items as w, i (w)}
				<ListRow name={w} menu={menu(i)} onopen={() => openRename(i)} dense testid="waiting-for-row" />
			{/each}
		</List>
		<p class="muted">Up to {MAX}. The order here is the order reps see. Renaming or removing one does not change next actions already set.</p>
	{/if}
</section>

<Dialog bind:open title={editing === null ? 'Add to the list' : 'Rename'}>
	<form class="ui-form" onsubmit={save} novalidate>
		<FormMessage message={draftError} />
		<Field label="Waiting for" hint="Up to {MAX_CHARS} characters.">
			{#snippet children(a)}<input class="input" bind:value={draft} maxlength={MAX_CHARS} {...a.input} data-testid="waiting-for-input" />{/snippet}
		</Field>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn primary" data-testid="waiting-for-save">{editing === null ? 'Add' : 'Save'}</button>
		</div>
	</form>
</Dialog>

<style>
	.muted {
		margin: var(--space-3) 0 0;
		color: var(--text-2);
	}
</style>
