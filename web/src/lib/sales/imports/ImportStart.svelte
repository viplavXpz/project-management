<script lang="ts">
	/**
	 * Step one of an import: choose an Apollo list or a file. Reading it stages the rows and
	 * shows what an import would do; nothing is added to people yet.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Field from '$lib/ui/Field.svelte';
	import { api } from '$lib/api/client';
	import { previewApollo, previewFile, result } from './api';
	import type { ApolloListView, ImportPreview } from './types';

	let { onpreview }: { onpreview: (p: ImportPreview) => void } = $props();

	let source = $state<'file' | 'apollo'>('file');
	let listId = $state('');
	let file = $state<File | null>(null);
	let busy = $state(false);
	let message = $state('');

	const ready = $derived(source === 'file' ? !!file : !!listId);

	// Apollo is asked for its lists only when the person chooses it (one read, nothing spent).
	let apolloLists = $state<ApolloListView[] | null>(null);
	let apolloMessage = $state('');
	let apolloLoaded = $state(false);

	$effect(() => {
		if (source !== 'apollo' || apolloLoaded) return;
		apolloLoaded = true;
		void result<{ lists: ApolloListView[] }>(() => api(fetch, '/api/sales/imports/apollo/lists')).then((r) => {
			if (r.ok) apolloLists = r.data.lists;
			else apolloMessage = r.message;
		});
	});

	async function check() {
		if (busy || !ready) return;
		busy = true;
		message = '';
		const r = await result<ImportPreview>(() =>
			source === 'file' && file ? previewFile(fetch, file) : previewApollo(fetch, listId)
		);
		busy = false;
		if (r.ok) onpreview(r.data);
		else message = r.message;
	}
</script>

<section class="start" aria-labelledby="start-h">
	<h2 id="start-h">Bring in a list</h2>
	<fieldset>
		<legend class="sr-only">Where the list comes from</legend>
		<label class="choice"><input type="radio" bind:group={source} value="file" /> A spreadsheet (.csv or .xlsx)</label>
		<label class="choice"><input type="radio" bind:group={source} value="apollo" /> An Apollo list</label>
	</fieldset>

	{#if source === 'file'}
		<Field label="File" hint="Columns from the old sheet are recognised by themselves.">
			{#snippet children(a)}
				<input
					class="input"
					type="file"
					accept=".csv,.tsv,.txt,.xlsx,.xlsm"
					{...a.input}
					data-testid="import-file"
					onchange={(e) => (file = e.currentTarget.files?.[0] ?? null)}
				/>
			{/snippet}
		</Field>
	{:else if apolloLists === null}
		<p class="note" data-testid="apollo-unavailable" aria-live="polite">{apolloMessage || 'Asking Apollo for your lists…'}</p>
	{:else if apolloLists.length === 0}
		<p class="note">Apollo has no saved contact lists yet.</p>
	{:else}
		<Field label="Apollo list" hint="Only people already on the list are read. Nothing is spent in Apollo.">
			{#snippet children(a)}
				<select class="input" bind:value={listId} {...a.input} data-testid="import-apollo-list">
					<option value="">Choose a list…</option>
					{#each apolloLists as l (l.id)}
						<option value={l.id}>{l.name} ({l.count})</option>
					{/each}
				</select>
			{/snippet}
		</Field>
	{/if}

	<FormMessage {message} />
	<div class="actions">
		<button type="button" class="btn" aria-disabled={busy || !ready ? 'true' : undefined} onclick={check} data-testid="import-check">
			{busy ? 'Reading' : source === 'file' ? 'Check the file' : 'Check the list'}
		</button>
	</div>
</section>

<style>
	.start {
		display: grid;
		gap: var(--space-4);
		margin-bottom: var(--space-6);
	}
	h2 {
		margin: 0;
	}
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
	}
	.choice {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
	}
	.note {
		margin: 0;
		color: var(--text-2);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
</style>
