<script lang="ts">
	/**
	 * The Numbers panel (the Main number cell's editor): every number of the person, with Make main
	 * and Remove, and a box to add one. Each action goes straight to the lead page's own endpoints
	 * (`/api/sales/people/{id}/phones`) and is final as it is done (Remove asks first), so this editor
	 * saves nothing through the cell; it tells the table the new main number so the cell shows it.
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { PHONE_MESSAGES } from '../messages';
	import { removeBody, type RemoveContext } from '../numbers';
	import type { PhoneView } from '../types';
	import { personDetail } from './api';
	import type { PersonRow } from './columns';
	import { refusalSentence } from './query';

	let { row, onchanged, editor }: {
		row: PersonRow;
		/** The main number after a change (E.164), or null when none is left. */
		onchanged: (main: string | null) => void;
		editor: { cancel: () => void };
	} = $props();

	let open = $state(true);
	let phones = $state<PhoneView[]>([]);
	/** Where the lead stands, for what Remove says (the last number closes an open lead, D13). */
	let at = $state<RemoveContext>({ lane: 'working' });
	let loaded = $state(false);
	let message = $state('');
	let busy = $state(false);
	let raw = $state('');
	let makeMain = $state(false);
	const url = $derived(`/api/sales/people/${row.id}/phones`);

	async function load() {
		try {
			const detail = await personDetail(row.id);
			phones = detail.phones;
			at = { lane: detail.lane, status: detail.status, unknownCaller: detail.unknown_caller, apolloNumber: detail.apollo_number };
			onchanged((phones.find((p) => p.is_main) ?? phones[0])?.e164 ?? null);
		} catch (e) {
			message = e instanceof Error ? e.message : 'The numbers could not be loaded.';
		}
		loaded = true;
	}
	onMount(() => void load());

	/** One request; its refusal in plain words; then the list again. */
	async function run(request: () => Promise<Response>, done: string): Promise<boolean> {
		if (busy) return false;
		busy = true;
		message = '';
		try {
			const res = await request();
			if (!res.ok) {
				const body = await res.json().catch(() => null);
				const code = (body as { code?: string; error?: string } | null)?.code ?? (body as { error?: string } | null)?.error ?? '';
				message = PHONE_MESSAGES[code] ?? refusalSentence(body);
				return false;
			}
			toast(done);
			await load();
			return true;
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
			return false;
		} finally {
			busy = false;
		}
	}

	async function add(e: SubmitEvent) {
		e.preventDefault();
		if (!raw.trim()) {
			message = PHONE_MESSAGES.invalid_phone;
			return;
		}
		if (await run(() => sendJson(fetch, 'POST', url, { raw: raw.trim(), is_main: makeMain || phones.length === 0 }), 'Number added')) {
			raw = '';
			makeMain = false;
		}
	}
	async function remove(p: PhoneView) {
		const ok = await confirmAction({
			title: `Remove ${p.e164}?`,
			// Same words as the lead page: taking the last number closes the lead as No number found.
			body: removeBody(p.id, phones, at),
			confirmLabel: 'Remove',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (ok) await run(() => sendJson(fetch, 'DELETE', `${url}/${p.id}`), 'Number removed');
	}
</script>

<Dialog
	bind:open
	title="Numbers of {row.name}"
	description="One number is the main one: it is the one called first."
	onOpenChange={(o) => {
		if (!o) editor.cancel();
	}}
>
	<div class="numbers" data-testid="numbers-panel">
		{#if !loaded}
			<p class="state" role="status">Loading the numbers…</p>
		{:else if phones.length === 0}
			<p class="state">No number yet.</p>
		{:else}
			<ul class="list" aria-label="Numbers">
				{#each phones as p (p.id)}
					<li>
						<span class="num">{p.e164}</span>
						{#if p.is_main}
							<span class="main">Main</span>
						{:else}
							<button type="button" class="btn quiet small" aria-disabled={busy ? 'true' : undefined} onclick={() => void run(() => sendJson(fetch, 'PATCH', `${url}/${p.id}`, { is_main: true }), 'Main number changed')} data-testid="number-main">Make main</button>
						{/if}
						<button type="button" class="btn quiet small" aria-disabled={busy ? 'true' : undefined} onclick={() => void remove(p)} data-testid="number-remove">Remove</button>
					</li>
				{/each}
			</ul>
		{/if}
		<form class="add" onsubmit={add} novalidate>
			<label class="field">
				<span class="label">Add a number</span>
				<input class="input" type="tel" autocomplete="off" bind:value={raw} data-testid="number-add-raw" />
			</label>
			<label class="check"><input type="checkbox" bind:checked={makeMain} data-testid="number-add-main" /> Make it the main number</label>
			<button type="submit" class="btn" aria-disabled={busy ? 'true' : undefined} data-testid="number-add">Add</button>
		</form>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => editor.cancel()} data-testid="numbers-done">Done</button>
		</div>
	</div>
</Dialog>

<style>
	.numbers {
		display: grid;
		gap: var(--space-4);
	}
	.list {
		display: grid;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.num {
		flex: 1;
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
	}
	.main {
		font: var(--t-label);
		color: var(--text-2);
	}
	.add {
		display: grid;
		gap: var(--space-2);
	}
	.field {
		display: grid;
		gap: var(--space-1);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.state {
		margin: 0;
		color: var(--text-2);
	}
</style>
