<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { formatBytes } from '$lib/media/format';
	import type { FilePurpose } from '$lib/media/types';
	import { acceptFor, checkItemNames, MAX_ITEM_NAME, sequenceNames } from './plan';
	import { createUploader, type SlotTarget, type UploadItem } from './client.svelte';
	import { guardNavigation } from './leave';
	import UploadList from './UploadList.svelte';

	/**
	 * The accessible uploader. A real button opens the file chooser (dropping files is only an
	 * extra); each file gets a row with a labelled progress bar and named Pause/Resume and Cancel
	 * buttons; a polite live region announces each start, each quarter, completion and failure;
	 * after choosing files focus moves to the list heading; leaving the page while uploading asks
	 * first, for a closed tab and for a link inside the app alike (F-2).
	 *
	 * With `names` (files for a version without a fixed item), the chosen files are named first:
	 * one item per file, a name each (clients see item names, never file names, P-1/P-5). Unfinished
	 * uploads from a closed tab are listed once per page by `UnfinishedUploads`, not here (P-4).
	 */
	let {
		project,
		purpose,
		versionId = null,
		slot = null,
		title = 'Upload files',
		level = 2,
		note = null,
		names = null,
		busy = $bindable(false),
		onuploaded,
		onstarted
	}: {
		project: string;
		purpose: FilePurpose;
		versionId?: string | null;
		slot?: SlotTarget | null;
		title?: string;
		/** Heading level of the title (the list heading is one lower). */
		level?: 2 | 3 | 4;
		/** Briefs only: a note sent with every file. */
		note?: string | null;
		/**
		 * Name each file's item before it is sent: `base` numbers them ("Still 01", …; null: empty
		 * fields, the server names any left empty "Master 1", "Item 1", …), `taken` are the
		 * milestone's item names (the numbering continues after them), `inVersion` the names this
		 * version already holds (refused: that would replace a file; Replace does that).
		 */
		names?: { base: string | null; taken: string[]; inVersion: string[]; emptyHint?: string } | null;
		/** Whether anything is still being sent (bindable: a parent keeps a busy uploader open). */
		busy?: boolean;
		onuploaded?: (fileId: string, item: UploadItem) => void;
		/** Called with the files once they are queued (a page may clear a per-batch note, P-10). */
		onstarted?: (files: File[]) => void;
	} = $props();

	const mutator = useMutator();
	const uploader = untrack(() =>
		createUploader({
			project,
			purpose,
			versionId,
			slot,
			mutator,
			onUploaded: (fileId, item) => onuploaded?.(fileId, item)
		})
	);

	const uid = `uploader-${Math.random().toString(36).slice(2, 8)}`;
	const multiple = $derived(!slot);
	const naming = $derived(!!names && !slot && !!versionId);
	const accept = $derived(acceptFor(purpose));
	const kinds = $derived(
		purpose === 'brief'
			? 'Videos, images, 3D models (GLB), PDF, Office, ZIP, CAD and Adobe files'
			: 'MP4 or MOV videos, JPG, PNG, TIFF, EXR or PSD images, and GLB 3D models'
	);

	let input: HTMLInputElement | undefined = $state();
	let chooseButton: HTMLButtonElement | undefined = $state();
	let list: UploadList | undefined = $state();
	let dragging = $state(false);

	// The naming step (P-1, P-5).
	let staged = $state<File[]>([]);
	let draftNames = $state<string[]>([]);
	let base = $state('');
	let nameErrors = $state<(string | null)[]>([]);
	let namingHeading: HTMLElement | undefined = $state();

	$effect(() => {
		busy = uploader.busy;
	});

	onDestroy(() => uploader.destroy());

	// Closing the tab or going to another site while a file is still being sent asks first.
	$effect(() => {
		if (!uploader.busy) return;
		const warn = (e: BeforeUnloadEvent) => {
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});
	// A link inside the app too (F-2): SvelteKit navigations never fire `beforeunload`.
	beforeNavigate((nav) => guardNavigation(nav, uploader.busy));

	function queue(files: File[], itemNames?: string[]) {
		uploader.add(files, { note, names: itemNames });
		onstarted?.(files);
	}

	async function picked(files: FileList | null | undefined) {
		if (!files || files.length === 0) return;
		const chosen = multiple ? [...files] : [files[0]];
		if (input) input.value = '';
		if (naming && names) {
			staged = chosen;
			base = names.base ?? '';
			draftNames = names.base ? sequenceNames(names.base, chosen.length, names.taken) : chosen.map(() => '');
			nameErrors = chosen.map(() => null);
			await tick();
			namingHeading?.focus();
			return;
		}
		queue(chosen);
		await list?.focus();
	}

	function renumber() {
		if (!names) return;
		const b = base.trim();
		if (!b) return;
		draftNames = sequenceNames(b, staged.length, names.taken);
		nameErrors = staged.map(() => null);
	}

	async function startNamed(e: SubmitEvent) {
		e.preventDefault();
		if (!names) return;
		nameErrors = checkItemNames(draftNames, names.inVersion, true);
		const first = nameErrors.findIndex((x) => x !== null);
		if (first >= 0) {
			await tick();
			document.getElementById(`${uid}-name-${first}`)?.focus();
			return;
		}
		const files = staged;
		const itemNames = draftNames.map((n) => n.trim());
		staged = [];
		draftNames = [];
		queue(files, itemNames);
		await list?.focus();
	}

	async function cancelNaming() {
		staged = [];
		draftNames = [];
		nameErrors = [];
		await tick();
		chooseButton?.focus();
	}

	function onDrop(e: DragEvent) {
		e.preventDefault();
		dragging = false;
		void picked(e.dataTransfer?.files);
	}
</script>

<section class="uploader" aria-labelledby="{uid}-title" data-testid="uploader">
	<svelte:element this={`h${level}`} id="{uid}-title" class="title">{title}</svelte:element>

	{#if staged.length === 0}
		<div
			class="drop"
			class:dragging
			role="group"
			aria-labelledby="{uid}-title"
			aria-describedby="{uid}-hint"
			ondragover={(e) => {
				e.preventDefault();
				dragging = true;
			}}
			ondragleave={() => (dragging = false)}
			ondrop={onDrop}
		>
			<button type="button" class="btn" bind:this={chooseButton} onclick={() => input?.click()} aria-describedby="{uid}-hint">
				{multiple ? 'Choose files' : 'Choose a file'}
			</button>
			<span class="drop-hint muted" aria-hidden="true">or drop {multiple ? 'them' : 'it'} here</span>
			<p class="hint" id="{uid}-hint">
				{kinds}. Up to {purpose === 'final' ? '10' : '2'} GB per file.{#if purpose === 'review'}{' '}1080p previews are ready fastest.{/if}{#if naming}{' '}Each file becomes its own item, and you name the items next: the client sees those names, never the files’ names.{/if}
			</p>
		</div>
	{:else if names}
		<form class="naming" onsubmit={startNamed} novalidate data-testid="name-items">
			<svelte:element this={`h${level + 1}`} class="list-title" tabindex="-1" bind:this={namingHeading}>
				Name the {staged.length === 1 ? 'item' : `${staged.length} items`}
			</svelte:element>
			<p class="hint" id="{uid}-naming-hint">
				The client sees these names, never the files’ names.
				{names.base === null
					? (names.emptyHint ?? 'Leave a name empty and it is called “Item” with the next number.')
					: 'Change any of them, or number them from another name.'}
			</p>
			{#if names.base !== null && staged.length > 1}
				<div class="renumber">
					<label for="{uid}-base">Number them as</label>
					<input id="{uid}-base" class="input" type="text" maxlength={MAX_ITEM_NAME} autocomplete="off" bind:value={base} />
					<button type="button" class="btn quiet" onclick={renumber}>Renumber</button>
				</div>
			{/if}
			<ol class="names">
				{#each staged as file, i (i)}
					<li>
						<label for="{uid}-name-{i}">
							Item name for <span class="file">{file.name}</span>
							<span class="muted">({formatBytes(file.size)})</span>
						</label>
						<input
							id="{uid}-name-{i}"
							class="input"
							type="text"
							maxlength={MAX_ITEM_NAME + 1}
							autocomplete="off"
							placeholder={names.base === null ? 'Left empty: named for you' : undefined}
							bind:value={draftNames[i]}
							aria-invalid={nameErrors[i] ? 'true' : undefined}
							aria-describedby="{uid}-naming-hint{nameErrors[i] ? ` ${uid}-name-${i}-error` : ''}"
							data-testid="item-name-input"
						/>
						<FormMessage message={nameErrors[i] ?? ''} id="{uid}-name-{i}-error" />
					</li>
				{/each}
			</ol>
			<div class="actions">
				<button type="submit" class="btn" data-testid="start-named-upload">
					Upload {staged.length === 1 ? 'the file' : `${staged.length} files`}
				</button>
				<button type="button" class="btn quiet" onclick={cancelNaming}>Choose other files</button>
			</div>
		</form>
	{/if}
	<input
		bind:this={input}
		type="file"
		{multiple}
		{accept}
		hidden
		data-testid="upload-input"
		onchange={(e) => picked(e.currentTarget.files)}
	/>

	<UploadList bind:this={list} {uploader} level={(level + 1) as 3 | 4 | 5} fallback={() => chooseButton} />

	<p class="sr-only" role="status" aria-live="polite" data-testid="upload-announcer">{uploader.announcement}</p>
</section>

<style>
	.uploader {
		display: grid;
		gap: var(--space-4);
		min-width: 0;
	}
	.title,
	.list-title {
		margin: 0;
	}
	.list-title:focus {
		outline: none;
	}
	.list-title:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.drop {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-5);
		border: 2px dashed var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.drop.dragging {
		border-color: var(--text-strong);
		background: var(--surface-2);
	}
	.drop .hint {
		flex-basis: 100%;
		margin: 0;
	}
	/* Dropping is a pointer enhancement: phones and tablets just get the button. */
	@media (pointer: coarse) {
		.drop-hint {
			display: none;
		}
	}
	.naming {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.naming .hint {
		margin: 0;
	}
	.renumber {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.renumber .input {
		width: auto;
		flex: 1 1 10rem;
	}
	.names {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: var(--space-3);
	}
	.names li {
		display: grid;
		gap: var(--space-1);
	}
	.file {
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	@media (max-width: 480px) {
		.drop {
			padding: var(--space-4);
		}
		.drop .btn,
		.actions .btn {
			width: 100%;
		}
	}
</style>
