<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { FilePurpose } from '$lib/media/types';
	import { acceptFor } from './plan';
	import { createUploader, type SlotTarget, type UnfinishedUpload, type UploadItem } from './client.svelte';
	import UploadRow from './UploadRow.svelte';

	/**
	 * The accessible uploader. A real button opens the file chooser (dropping files is only an
	 * extra); each file gets a row with a labelled progress bar and named Pause/Resume and Cancel
	 * buttons; a polite live region announces each start, each quarter, completion and failure;
	 * after choosing files focus moves to the list heading; leaving the page while uploading asks
	 * first. Unfinished uploads from a closed tab are listed with a way to continue them.
	 */
	let {
		project,
		purpose,
		versionId = null,
		slot = null,
		title = 'Upload files',
		level = 2,
		note = null,
		onuploaded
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
		onuploaded?: (fileId: string, item: UploadItem) => void;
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
	const accept = $derived(acceptFor(purpose));
	const kinds = $derived(
		purpose === 'brief'
			? 'Videos, images, 3D models (GLB), PDF, Office, ZIP, CAD and Adobe files'
			: 'MP4 or MOV videos, JPG, PNG, TIFF, EXR or PSD images, and GLB 3D models'
	);

	let input: HTMLInputElement | undefined = $state();
	let resumeInput: HTMLInputElement | undefined = $state();
	let listHeading: HTMLElement | undefined = $state();
	let resumeTarget: string | null = null;
	let dragging = $state(false);
	let rowErrors = $state<Record<string, string>>({});
	let unfinishedErrors = $state<Record<string, string>>({});

	onMount(() => {
		void uploader.loadUnfinished();
	});
	onDestroy(() => uploader.destroy());

	// Leaving the page while a file is still being sent asks first.
	$effect(() => {
		if (!uploader.busy) return;
		const warn = (e: BeforeUnloadEvent) => {
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});

	async function focusList() {
		await tick();
		listHeading?.focus();
	}

	async function picked(files: FileList | null | undefined) {
		if (!files || files.length === 0) return;
		const chosen = multiple ? [...files] : [files[0]];
		uploader.add(chosen, { note });
		if (input) input.value = '';
		await focusList();
	}

	function toggle(item: UploadItem) {
		rowErrors[item.id] = '';
		if (item.state === 'paused' || item.state === 'failed') void uploader.resume(item.id);
		else uploader.pause(item.id);
	}

	async function cancel(item: UploadItem) {
		rowErrors[item.id] = '';
		const trigger = document.activeElement as HTMLElement | null;
		if (item.sessionId) {
			const ok = await confirmAction({
				title: `Cancel the upload of ${item.name}?`,
				body: 'What has been sent so far is discarded, and the file has to be uploaded again from the start.',
				confirmLabel: 'Cancel upload',
				cancelLabel: 'Keep uploading',
				danger: true
			});
			if (!ok) {
				trigger?.focus();
				return;
			}
		}
		const result = await uploader.cancel(item.id);
		if (result.status !== 'ok') {
			rowErrors[item.id] = messageOf(result, { confirmed: !!item.sessionId });
			return;
		}
		if (!uploader.items.some((i) => i.id === item.id)) await focusList();
	}

	async function remove(item: UploadItem) {
		uploader.remove(item.id);
		await focusList();
	}

	function chooseResume(u: UnfinishedUpload) {
		unfinishedErrors[u.sessionId] = '';
		resumeTarget = u.sessionId;
		resumeInput?.click();
	}

	async function resumePicked(files: FileList | null | undefined) {
		const target = resumeTarget;
		const file = files?.[0];
		if (resumeInput) resumeInput.value = '';
		if (!target || !file) return;
		const result = await uploader.resumeWith(target, file);
		if (result.ok) await focusList();
		else unfinishedErrors[target] = result.message;
	}

	async function discard(u: UnfinishedUpload) {
		unfinishedErrors[u.sessionId] = '';
		const ok = await confirmAction({
			title: `Discard the unfinished upload of ${u.name}?`,
			body: 'What has been sent so far is deleted. You can’t undo this.',
			confirmLabel: 'Discard upload',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await uploader.discard(u.sessionId);
		const message = messageOf(result, { confirmed: true });
		if (message) unfinishedErrors[u.sessionId] = message;
	}

	function onDrop(e: DragEvent) {
		e.preventDefault();
		dragging = false;
		void picked(e.dataTransfer?.files);
	}
</script>

<section class="uploader" aria-labelledby="{uid}-title" data-testid="uploader">
	<svelte:element this={`h${level}`} id="{uid}-title" class="title">{title}</svelte:element>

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
		<button type="button" class="btn" onclick={() => input?.click()} aria-describedby="{uid}-hint">
			{multiple ? 'Choose files' : 'Choose a file'}
		</button>
		<span class="drop-hint muted" aria-hidden="true">or drop {multiple ? 'them' : 'it'} here</span>
		<p class="hint" id="{uid}-hint">{kinds}. Up to 10 GB per file.</p>
		<input
			bind:this={input}
			type="file"
			{multiple}
			{accept}
			hidden
			data-testid="upload-input"
			onchange={(e) => picked(e.currentTarget.files)}
		/>
		<input
			bind:this={resumeInput}
			type="file"
			{accept}
			hidden
			data-testid="resume-input"
			onchange={(e) => resumePicked(e.currentTarget.files)}
		/>
	</div>

	{#if uploader.unfinished.length > 0}
		<div class="unfinished" data-testid="unfinished-uploads">
			<svelte:element this={`h${level + 1}`} class="list-title">Unfinished uploads</svelte:element>
			<ul>
				{#each uploader.unfinished as u (u.sessionId)}
					<li class="unfinished-row" data-testid="unfinished-row">
						<p class="unfinished-text" id="{uid}-{u.sessionId}-text">
							Unfinished: {u.name} ({u.percent} %). Choose the same file to continue.
						</p>
						<div class="actions">
							<button
								type="button"
								class="btn secondary"
								onclick={() => chooseResume(u)}
								aria-describedby={unfinishedErrors[u.sessionId] ? `${uid}-${u.sessionId}-error` : undefined}
							>
								Choose file<span class="sr-only"> to continue {u.name}</span>
							</button>
							<button type="button" class="link-button" onclick={() => discard(u)}>
								Discard<span class="sr-only"> unfinished upload of {u.name}</span>
							</button>
						</div>
						<FormMessage message={unfinishedErrors[u.sessionId] ?? ''} id="{uid}-{u.sessionId}-error" />
					</li>
				{/each}
			</ul>
		</div>
	{/if}

	{#if uploader.items.length > 0}
		<svelte:element
			this={`h${level + 1}`}
			class="list-title"
			tabindex="-1"
			bind:this={listHeading}
			data-testid="upload-list-heading"
		>
			Uploads ({uploader.items.length})
		</svelte:element>
		<ul class="rows">
			{#each uploader.items as item (item.id)}
				<UploadRow
					{item}
					actionError={rowErrors[item.id] ?? ''}
					ontoggle={() => toggle(item)}
					oncancel={() => cancel(item)}
					onremove={() => remove(item)}
				/>
			{/each}
		</ul>
	{/if}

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
		outline: 2px solid var(--accent);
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
		border-color: var(--accent);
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
	ul {
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.unfinished {
		display: grid;
		gap: var(--space-3);
	}
	.unfinished-row {
		list-style: none;
		padding: var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
		display: grid;
		gap: var(--space-2);
	}
	.unfinished-text {
		margin: 0;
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
		.drop .btn {
			width: 100%;
		}
	}
</style>
