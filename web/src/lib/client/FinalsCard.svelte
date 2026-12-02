<script lang="ts">
	/**
	 * The final files on the project page. The card stays for the life of the project: each file
	 * with its size and its own button; once every download was started it folds to one line with
	 * "Download again". `main`: the first file still to fetch gets the page's orange button.
	 */
	import { onMount } from 'svelte';
	import type { ClientProgress } from '$lib/home/types';
	import { istToday, rowDay } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { DOWNLOAD } from '$lib/ui/icons';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { downloadFile } from '$lib/project/download';
	import { finalStarted, startedFinals } from './finals-seen';

	let { id, userId, ready, main, readOnly = false }: {
		id: string;
		userId: string;
		ready: NonNullable<ClientProgress['files_ready']>;
		/** No other thing on the page has the orange button. */
		main: boolean;
		/** A preview: downloads are logged acts of the person, so there is no button. */
		readOnly?: boolean;
	} = $props();

	const m = useMutator();
	let started = $state<Record<string, string>>({});
	let hydrated = $state(false);
	let again = $state(false);
	let fetching = $state('');
	let messages = $state<Record<string, string>>({});
	onMount(() => {
		started = startedFinals(userId, id);
		hydrated = true;
	});

	const next = $derived(ready.files.find((f) => !started[f.file_id])?.file_id);
	const lastDay = $derived(ready.files.map((f) => started[f.file_id] ?? '').sort().at(-1) ?? '');
	const folded = $derived(!next && !again);
	const total = $derived(ready.files.reduce((sum, f) => sum + f.size_bytes, 0));
	/** Above this a phone should be on Wi-Fi. */
	const BIG = 100 * 1024 * 1024;

	async function get(file: string) {
		if (m.busy) return;
		messages[file] = '';
		fetching = file;
		const problem = await downloadFile(m, id, file);
		fetching = '';
		messages[file] = problem;
		if (problem) return;
		const day = istToday();
		finalStarted(userId, id, file, day);
		started = { ...started, [file]: day };
		if (!ready.files.some((f) => !started[f.file_id])) {
			finalStarted(userId, id, `all:${ready.released_on}`, day);
			// The list stays open for this visit: a download that fails can be tried again at once.
			again = true;
		}
	}
</script>

<section class="finals" aria-labelledby="finals-h" data-testid="finals-card">
	<h2 id="finals-h" tabindex="-1">{next ? 'Your final files are ready' : 'Final files'}</h2>
	{#if folded}
		<p class="fold">
			<span>Download started {rowDay(lastDay)}</span>
			<button type="button" class="btn text" onclick={() => (again = true)}>Download again</button>
		</p>
	{:else}
		{#if !readOnly && total > BIG}<p>{formatBytes(total)} in all. On a phone, use Wi-Fi.</p>{/if}
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ul role="list">
			{#each ready.files as f (f.file_id)}
				<li>
					<div class="what">
						<strong>{f.name}</strong>
						<span>{formatBytes(f.size_bytes)}{started[f.file_id] ? `, download started ${rowDay(started[f.file_id])}` : ''}</span>
					</div>
					{#if !readOnly}
						<button
							type="button"
							class="btn"
							class:quiet={!main || f.file_id !== next}
							disabled={!hydrated}
							aria-disabled={m.busy ? 'true' : undefined}
							aria-label="{started[f.file_id] ? 'Download again' : 'Download'}, {f.name}"
							data-testid="download-final"
							onclick={() => get(f.file_id)}
							><Icon path={DOWNLOAD} size={20} />{fetching === f.file_id ? 'Starting' : started[f.file_id] ? 'Download again' : 'Download'}</button
						>
					{/if}
					<div class="msg"><FormMessage message={messages[f.file_id] ?? ''} /></div>
				</li>
			{/each}
		</ul>
	{/if}
</section>

<style>
	.finals {
		background: var(--surface-1);
		border: 1px solid transparent;
		border-radius: var(--radius-card);
		padding: var(--space-5);
		margin: 0 0 var(--space-5);
	}
	h2 {
		margin: 0;
	}
	h2:focus:not(:focus-visible) {
		outline: none;
	}
	p {
		margin: var(--space-1) 0 0;
		color: var(--text);
	}
	.fold {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-2);
	}
	ul {
		list-style: none;
		margin: var(--space-2) 0 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: 0 var(--space-4);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
	}
	li:last-child {
		padding-bottom: 0;
	}
	.what {
		display: grid;
		min-width: 0;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.what span {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
	}
	.msg {
		grid-column: 1 / -1;
	}
	@media (max-width: 767px) {
		.finals {
			padding: var(--space-4);
		}
		li {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-2);
		}
	}
</style>
