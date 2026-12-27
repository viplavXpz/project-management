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
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { keepReading, previewFile, readApolloList, readingToResume, rememberReading, result, type ApolloReading } from './api';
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
	// Each check is a run; "Stop waiting" ends the one going (round 6, 5.1), and a late answer of
	// an ended run changes nothing.
	let runs = 0;
	// The run going is a wait for Apollo (it can be stopped, even with the spreadsheet chosen).
	let waiting = $state(false);
	/** Said in the live line once a wait is stopped (round 7, 6.9). */
	let stopped = $state(false);
	let checkBtn: HTMLButtonElement | undefined = $state();

	// Back on the page while Apollo's list was being read (round 5, 5.1): go on waiting for it.
	// With Apollo not set up, the remembered reading is forgotten (round 6, 5.1).
	onMount(() => {
		const r = readingToResume(apolloSetUp);
		if (!r) return;
		source = 'apollo';
		listId = r.list;
		void check(r);
	});

	const ready = $derived(source === 'file' ? !!file : apolloSetUp !== false && !!listId);
	const notSetUp = $derived(source === 'apollo' && apolloSetUp === false);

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

	/** `resume`: go on with a reading this browser was waiting for. */
	async function check(resume?: ApolloReading) {
		if (busy || !ready) return;
		const run = ++runs;
		const live = () => run === runs && !gone;
		busy = true;
		message = '';
		read = null;
		stopped = false;
		const list = listId;
		waiting = !(source === 'file' && file);
		const r = waiting
			? await readApolloList(
					fetch,
					list,
					(n) => {
						if (live()) read = n;
					},
					undefined,
					() => !live(),
					{ token: resume?.token, remember: keepReading(list, resume?.started ?? Date.now(), live) }
				)
			: await result<ImportPreview>(() => previewFile(fetch, file!));
		if (!live()) return;
		busy = false;
		waiting = false;
		read = null;
		if (r.ok) onpreview(r.data);
		else message = r.message;
	}

	/** Stop waiting for Apollo's list (round 6, 5.1): forget the reading, so a file can be checked at once.
	 *  The pressed button goes, so the focus goes to "Check the list" (never to the page), and the live
	 *  line says it stopped (round 7, 6.9). */
	function stopWaiting() {
		runs += 1;
		rememberReading(null);
		busy = false;
		waiting = false;
		read = null;
		message = '';
		stopped = true;
		void tick().then(() => checkBtn?.focus());
	}

	const reading = $derived(busy && waiting && read !== null);
	// Another source chosen: the stop is old news.
	$effect(() => {
		void source;
		untrack(() => {
			if (!waiting) stopped = false;
		});
	});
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
		<p class="note" id="import-apollo-why" data-testid="apollo-unavailable"><ApolloNotSetUp /></p>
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

	{#if source === 'apollo' || waiting || stopped}
		<!-- Kept mounted while Apollo is the source or its wait runs, so the start is announced, once
		     (round 6, 5.8), and so is the stop (round 7);
		     the running count sits outside it, so it is not read out on every ask. -->
		<p class="note" class:idle={!reading && !stopped} aria-live="polite" data-testid="import-reading">{#if reading}Reading the list from Apollo. It goes on while this page is open.{:else if stopped}Stopped waiting.{/if}</p>
		{#if reading && read !== null}<p class="note" data-testid="import-read-count">{read.toLocaleString('en-IN')} {read === 1 ? 'contact' : 'contacts'} so far.</p>{/if}
	{/if}
	<FormMessage {message} />
	<div class="actions">
		<!-- Apollo not set up: the line above says why, once (round 6, 5.10). -->
		<button type="button" class="btn" bind:this={checkBtn} aria-disabled={busy || !ready ? 'true' : undefined} aria-describedby={notSetUp ? 'import-apollo-why' : !ready ? 'import-check-why' : undefined} onclick={() => check()} data-testid="import-check">
			{busy ? 'Reading' : source === 'file' ? 'Check the file' : 'Check the list'}
		</button>
		{#if busy && waiting}<button type="button" class="btn quiet" onclick={stopWaiting} data-testid="import-stop">Stop waiting</button>{/if}
		{#if !ready && !notSetUp}<span class="note" id="import-check-why" data-testid="import-check-why">{source === 'file' ? 'Choose a file first.' : 'Choose a list first.'}</span>{/if}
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
