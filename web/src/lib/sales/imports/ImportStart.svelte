<script lang="ts">
	/**
	 * Step one of an import: choose an Apollo list or a file. Reading it stages the rows and
	 * shows what an import would do; nothing is added to people yet.
	 */
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { api } from '$lib/api/client';
	import ApolloNotSetUp from './ApolloNotSetUp.svelte';
	import { isSheetName } from './mapping';
	import { onDestroy, onMount } from 'svelte';
	import { previewFile, readApolloList, rememberReading, rememberedReading, result } from './api';
	import type { ApolloListView, ImportPreview } from './types';

	let { onpreview, apolloSetUp = null }: { onpreview: (p: ImportPreview) => void; apolloSetUp?: boolean | null } = $props();

	let source = $state<'file' | 'apollo'>('file');
	let listId = $state('');
	let file = $state<File | null>(null);
	let picker: HTMLInputElement | undefined = $state();
	let over = $state(false);
	let busy = $state(false);
	let message = $state('');
	// An Apollo list is read in the background (round 4, 9.6): the contacts read so far.
	let read = $state<number | null>(null);
	let gone = false;
	onDestroy(() => (gone = true));

	// Back on the page while Apollo's list was being read (round 5, 5.1): go on waiting for it.
	onMount(() => {
		const r = rememberedReading();
		if (!r || apolloSetUp === false) return;
		source = 'apollo';
		listId = r.list;
		void check(r.token);
	});

	const ready = $derived(source === 'file' ? !!file : apolloSetUp !== false && !!listId);

	// Apollo is asked for its lists only when the person chooses it (one read, nothing spent).
	let apolloLists = $state<ApolloListView[] | null>(null);
	let apolloMessage = $state('');
	let apolloLoaded = $state(false);

	$effect(() => {
		if (source !== 'apollo' || apolloLoaded || apolloSetUp === false) return;
		apolloLoaded = true;
		void result<{ lists: ApolloListView[] }>(() => api(fetch, '/api/sales/imports/apollo/lists')).then((r) => {
			if (r.ok) apolloLists = r.data.lists;
			else apolloMessage = r.message;
		});
	});

	function take(files: FileList | null | undefined) {
		const f = files?.[0];
		if (!f) return;
		if (!isSheetName(f.name)) {
			message = 'That is not a spreadsheet. Choose a .csv or .xlsx file.';
			return;
		}
		message = '';
		file = f;
		if (picker) picker.value = '';
	}

	/** `token`: go on with a reading this browser was waiting for. */
	async function check(token?: string) {
		if (busy || !ready) return;
		busy = true;
		message = '';
		read = null;
		const list = listId;
		const r =
			source === 'file' && file
				? await result<ImportPreview>(() => previewFile(fetch, file!))
				: await readApolloList(fetch, list, (n) => (read = n), undefined, () => gone, {
						token,
						remember: (t) => rememberReading(t ? { list, token: t } : null)
					});
		busy = false;
		read = null;
		if (gone) return;
		if (r.ok) onpreview(r.data);
		else message = r.message;
	}
</script>

<section class="start" aria-labelledby="start-h">
	<h2 id="start-h">Bring in a list</h2>
	<!-- Two plain choices, the kit's one chip (`.btn.quiet.choice`), as on Companies and the Inbox. -->
	<div class="source" role="group" aria-label="Where the list comes from">
		<button type="button" class="btn quiet choice" aria-pressed={source === 'file'} onclick={() => (source = 'file')}>A spreadsheet (.csv or .xlsx)</button>
		<button type="button" class="btn quiet choice" aria-pressed={source === 'apollo'} onclick={() => (source = 'apollo')}>An Apollo list</button>
	</div>

	{#if source === 'file'}
		<div
			class="drop"
			class:over
			role="group"
			aria-label="Spreadsheet"
			ondragover={(e) => {
				e.preventDefault();
				over = true;
			}}
			ondragleave={() => (over = false)}
			ondrop={(e) => {
				e.preventDefault();
				over = false;
				take(e.dataTransfer?.files);
			}}
		>
			<span class="what">
				{#if file}<strong>{file.name}</strong>{:else}Drop the spreadsheet here{/if}
				<span class="small">We match the columns for you.</span>
			</span>
			<button type="button" class="btn quiet small" onclick={() => picker?.click()} data-testid="import-choose">{file ? 'Choose another' : 'Choose a file'}</button>
			<input
				bind:this={picker}
				type="file"
				hidden
				accept=".csv,.tsv,.txt,.xlsx,.xlsm"
				data-testid="import-file"
				onchange={(e) => take(e.currentTarget.files)}
			/>
		</div>
	{:else if apolloSetUp === false}
		<p class="note" data-testid="apollo-unavailable"><ApolloNotSetUp /></p>
	{:else if apolloLists === null}
		<p class="note" data-testid="apollo-unavailable" aria-live="polite">{apolloMessage || 'Asking Apollo for your lists…'}</p>
	{:else if apolloLists.length === 0}
		<p class="note">Apollo has no saved contact lists yet.</p>
	{:else}
		<Field label="Apollo list" hint="Only people already on the list are read. Nothing is spent in Apollo.">
			{#snippet children(a)}
				<Select bind:value={listId} placeholder="Choose a list…" options={(apolloLists ?? []).map((l) => ({ value: l.id, label: `${l.name} (${l.count})` }))} testid="import-apollo-list" {...a.kit} />
			{/snippet}
		</Field>
	{/if}

	{#if source === 'apollo'}
		<!-- Kept mounted while Apollo is the source, so the progress is announced (round 5, 5.1). -->
		<p class="note" class:idle={!(busy && read !== null)} aria-live="polite" data-testid="import-reading">{#if busy && read !== null}Reading the list from Apollo: {read.toLocaleString('en-IN')} {read === 1 ? 'contact' : 'contacts'} so far. A long list takes a few minutes. Stay on this page until it finishes.{/if}</p>
	{/if}
	<FormMessage {message} />
	<div class="actions">
		<button type="button" class="btn" aria-disabled={busy || !ready ? 'true' : undefined} aria-describedby={!ready ? 'import-check-why' : undefined} onclick={() => check()} data-testid="import-check">
			{busy ? 'Reading' : source === 'file' ? 'Check the file' : 'Check the list'}
		</button>
		{#if !ready}<span class="note" id="import-check-why" data-testid="import-check-why">{source === 'file' ? 'Choose a file first.' : apolloSetUp === false ? 'Apollo is not set up.' : 'Choose a list first.'}</span>{/if}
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
	.source {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.drop {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-4);
		padding: var(--space-4);
		border: 1px dashed var(--control-line);
		border-radius: var(--radius-input);
		color: var(--text-strong);
	}
	.over {
		background: var(--surface-2);
	}
	.what {
		display: grid;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.note {
		margin: 0;
		color: var(--text-2);
	}
	/* Empty: out of the layout, still in the accessibility tree (a live region must exist first). */
	.idle {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
</style>
