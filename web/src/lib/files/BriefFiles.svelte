<script lang="ts">
	/**
	 * The brief, on the Files page of both sides: one line each, with Download, a picture to open for
	 * images, and Remove where the API allows it. Adding: choose or drop, say what each is when it
	 * helps, add. A client's note is fixed once the file is there, so it is asked before; the studio
	 * can change a note later, and reads why a file could not be prepared.
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { onDestroy, tick, untrack } from 'svelte';
	import { beforeNavigate, invalidateAll } from '$app/navigation';
	import { api, sendJson } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import { fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import type { BriefFileClient, BriefFileStudio, MediaManifest } from '$lib/media/types';
	import { flagSentences } from '$lib/admin/errors';
	import { finalStatusText, kindLabel, thumbnailSource } from '$lib/project/files';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { DOWNLOAD, INFO, UPLOAD } from '$lib/ui/icons';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { createUploader } from '$lib/upload/client.svelte';
	import { guardNavigation } from '$lib/upload/leave';
	import { acceptFor } from '$lib/upload/plan';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import UploadList from '$lib/upload/UploadList.svelte';
	import { downloadFile } from '$lib/project/download';

	let { id, files, canUpload, archived, readOnly, studio = false, editAnyNote = false, whyNoUpload = null }: {
		id: string;
		files: (BriefFileClient | BriefFileStudio)[];
		canUpload: boolean;
		archived: boolean;
		/** A preview: looking only. */
		readOnly: boolean;
		studio?: boolean;
		/** Studio with `project.edit`: may change anyone's note. */
		editAnyNote?: boolean;
		/** Why this person can't add files here (a freelancer: UX 12.1), shown in place of the button. */
		whyNoUpload?: string | null;
	} = $props();

	const asStudio = (f: BriefFileClient | BriefFileStudio) => ('status' in f ? f : null);
	const isReady = (f: BriefFileClient | BriefFileStudio) => ('status' in f ? f.status === 'ready' : f.ready);
	const picture = (f: BriefFileClient | BriefFileStudio) =>
		f.media_kind === 'image' && isReady(f) && !asStudio(f)?.flags.includes('thumbnail_failed');

	const m = useMutator();
	const uid = $props.id();
	const busy = $derived(m.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});

	// ---- The list ----
	let thumbs = $state<Record<string, string>>({});
	const asked = new Set<string>();
	$effect(() => {
		for (const f of files) {
			if (!picture(f) || asked.has(f.id)) continue;
			asked.add(f.id);
			void fetchManifest(fetch, id, f.id)
				.then((man) => {
					const url = thumbnailSource(man);
					if (url) thumbs[f.id] = url;
				})
				.catch(() => {});
		}
	});

	let shown = $state<string | null>(null);
	let manifest = $state<MediaManifest | null>(null);
	let problem = $state('');
	let handle: ManifestHandle | null = null;
	$effect(() => {
		const f = shown;
		manifest = null;
		problem = '';
		if (!f) return;
		let gone = false;
		void loadManifest(fetch, id, f, { onChange: (x) => (manifest = x) })
			.then((h) => {
				if (gone) return h.dispose();
				handle = h;
				manifest = h.current;
			})
			.catch(() => (problem = 'The picture could not be loaded. Try again in a moment.'));
		return () => {
			gone = true;
			handle?.dispose();
			handle = null;
		};
	});

	// ---- A note changed later (studio) ----
	let editing = $state<string | null>(null);
	let draft = $state('');
	const mayNote = (f: BriefFileClient | BriefFileStudio) => studio && !archived && !readOnly && (f.mine || editAnyNote);
	async function saveNote(e: SubmitEvent, f: BriefFileClient | BriefFileStudio) {
		e.preventDefault();
		messages[f.id] = '';
		const r = await m.run(
			() => sendJson(fetch, 'PATCH', `/api/projects/${encodeURIComponent(id)}/brief/${encodeURIComponent(f.id)}`, { note: draft.trim() || null }),
			{ done: 'Note saved', onSettled: (x) => void (x.status === 'ok' && (editing = null)) }
		);
		messages[f.id] = messageOf(r);
	}

	async function download(f: BriefFileClient | BriefFileStudio) {
		messages[f.id] = '';
		messages[f.id] = await downloadFile(m, id, f.id);
	}

	async function remove(f: BriefFileClient | BriefFileStudio) {
		messages[f.id] = '';
		const ok = await confirmAction({
			title: `Remove ${f.name}?`,
			body: 'It goes for everyone on this project. This cannot be undone.',
			confirmLabel: 'Remove file',
			danger: true
		});
		if (!ok) return;
		const r = await m.run(
			() => api(fetch, `/api/projects/${encodeURIComponent(id)}/brief/${encodeURIComponent(f.id)}`, { method: 'DELETE' }),
			{ fallback: () => document.getElementById('brief') }
		);
		messages[f.id] = messageOf(r, { confirmed: true });
	}

	// ---- Adding ----
	const uploader = untrack(() =>
		createUploader({ project: id, purpose: 'brief', mutator: m, onUploaded: () => void invalidateAll() })
	);
	onDestroy(() => uploader.destroy());
	$effect(() => {
		if (!uploader.busy) return;
		const warn = (e: BeforeUnloadEvent) => {
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});
	beforeNavigate((nav) => guardNavigation(nav, uploader.busy));

	let input: HTMLInputElement | undefined = $state();
	let choose: HTMLButtonElement | undefined = $state();
	let list: UploadList | undefined = $state();
	let staged = $state<File[]>([]);
	let notes = $state<string[]>([]);
	let dragging = $state(false);

	async function picked(chosen: FileList | null | undefined) {
		if (!chosen?.length) return;
		staged = [...staged, ...chosen];
		notes = staged.map((_, i) => notes[i] ?? '');
		if (input) input.value = '';
		await tick();
		document.getElementById(`${uid}-note-0`)?.focus();
	}
	async function add(e: SubmitEvent) {
		e.preventDefault();
		staged.forEach((f, i) => uploader.add([f], { note: notes[i].trim() || null }));
		staged = [];
		notes = [];
		await list?.focus();
	}
</script>

<section
	id="brief"
	class:dragging
	aria-labelledby="brief-h"
	ondragover={(e) => {
		if (!canUpload) return;
		e.preventDefault();
		dragging = true;
	}}
	ondragleave={() => (dragging = false)}
	ondrop={(e) => {
		if (!canUpload) return;
		e.preventDefault();
		dragging = false;
		void picked(e.dataTransfer?.files);
	}}
>
	<h2 id="brief-h" tabindex="-1" class:big={studio}>{studio ? 'Brief (the client sees these)' : 'Brief'}</h2>
	{#if studio}
		<!-- S-2: a brief file keeps its own name, for the client too. Said first, before anything is added. -->
		<p class="warn" data-testid="brief-names-hint">
			<Icon path={INFO} size={18} />
			<span>Everyone on this project, the client included, sees these files under their own file names. Rename a file first if its name shouldn't be seen.</span>
		</p>
	{/if}
	{#if files.length === 0}
		<EmptyState testid="brief-empty" line={canUpload ? (studio ? 'No files yet. Add the brief, logos and references.' : 'No files yet. Add your brief, logos and references.') : 'No files yet.'} />
	{:else}
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ul role="list">
			{#each files as f (f.id)}
				<li data-testid="brief-row">
					{#if thumbs[f.id]}
						<button
							type="button"
							class="thumb"
							aria-expanded={shown === f.id}
							aria-label="{shown === f.id ? 'Close' : 'Look at'} {f.name}"
							onclick={() => (shown = shown === f.id ? null : f.id)}><img src={thumbs[f.id]} alt="" crossorigin="anonymous" loading="lazy" /></button
						>
					{/if}
					<div class="what">
						<strong data-focus-title>{f.name}</strong>
						<span>{kindLabel(f.media_kind)}, {formatBytes(f.size_bytes)}, {f.uploaded_by_name}{asStudio(f)?.from_client ? ' (client)' : ''}, {rowDay(istToday(new Date(f.uploaded_at)))}</span>
						{#if editing === f.id}
							<form class="one" onsubmit={(e) => saveNote(e, f)}>
								<label for="{uid}-edit">Note for {f.name}</label>
								<textarea id="{uid}-edit" class="input" rows="2" maxlength="300" bind:value={draft}></textarea>
								<div class="row">
									<button type="submit" class="btn quiet" aria-disabled={busy}>Save note</button>
									<button type="button" class="btn text" onclick={() => (editing = null)}>Cancel</button>
								</div>
							</form>
						{:else if f.note}<span class="note"><span class="sr-only">Note: </span>{f.note}</span>{/if}
						{#if !isReady(f)}<span>{asStudio(f) ? finalStatusText(asStudio(f)!.status, asStudio(f)!.failure_code) : 'Still being checked'}</span>{/if}
						{#each flagSentences(asStudio(f)?.flags ?? []) as sentence (sentence)}<span>{sentence}</span>{/each}
					</div>
					<div class="acts">
						{#if !readOnly}
							<button type="button" class="btn icon" aria-disabled={busy} aria-label="Download {f.name}" onclick={() => download(f)}
								><Icon path={DOWNLOAD} /></button
							>
						{/if}
						{#if mayNote(f) && editing !== f.id}
							<button
								type="button"
								class="btn text"
								onclick={() => {
									editing = f.id;
									draft = f.note ?? '';
								}}>{f.note ? 'Edit note' : 'Add note'}<span class="sr-only"> for {f.name}</span></button
							>
						{/if}
						{#if f.can_delete && !readOnly && !archived}
							<button type="button" class="btn text" aria-disabled={busy} aria-label="Remove {f.name}" onclick={() => remove(f)}>Remove</button>
						{/if}
					</div>
					<div class="wide">
						<FormMessage message={messages[f.id] ?? ''} />
						{#if shown === f.id}
							{#if manifest}<MediaStage {manifest} label={f.name} refresh={() => handle?.refresh() ?? Promise.resolve()} />
							{:else if problem}<p class="error-text">{problem}</p>
							{:else}<p role="status">Loading the picture</p>{/if}
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}

	{#if !studio}
		<p class="who">Everyone on this project can see and download these.</p>
	{/if}

	{#if canUpload}
		<UnfinishedUploads project={id} purposes={['brief']} level={2} onuploaded={() => void invalidateAll()} />
		{#if staged.length > 0}
			<form class="staged" onsubmit={add}>
				{#each staged as f, i (i)}
					<div class="one">
						<label for="{uid}-note-{i}">{f.name}, {formatBytes(f.size)}. What is this? (optional)</label>
						<input id="{uid}-note-{i}" class="input" type="text" maxlength="300" autocomplete="off" bind:value={notes[i]} />
					</div>
				{/each}
				<div class="row">
					<button type="submit" class="btn">{staged.length === 1 ? 'Add file' : `Add ${staged.length} files`}</button>
					<button
						type="button"
						class="btn text"
						onclick={async () => {
							staged = [];
							notes = [];
							await tick();
							choose?.focus();
						}}>Cancel</button
					>
				</div>
			</form>
		{:else}
			<button type="button" class="btn quiet add" bind:this={choose} onclick={() => input?.click()}><Icon path={UPLOAD} />{studio ? 'Add brief files' : 'Add files'}</button>
		{/if}
		<input bind:this={input} type="file" multiple accept={acceptFor('brief')} hidden data-testid="upload-input" onchange={(e) => picked(e.currentTarget.files)} />
		<UploadList bind:this={list} {uploader} level={3} fallback={() => choose} />
		<p class="sr-only" role="status" data-testid="upload-announcer">{uploader.announcement}</p>
	{:else if archived}
		<p>This project is archived, so no new files can be added.</p>
	{:else if whyNoUpload && !readOnly}
		<p class="who" data-testid="brief-why-no-upload">{whyNoUpload}</p>
	{/if}
</section>

<style>
	section {
		scroll-margin-top: calc(var(--top) + var(--space-4));
		border-radius: var(--radius-input);
	}
	.dragging {
		outline: 2px dashed var(--control-line);
		outline-offset: var(--space-3);
	}
	h2 {
		margin: 0;
		padding-bottom: var(--space-2);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	h2.big {
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: var(--space-3) 0;
	}
	/* The one thing to know before adding: normal size, with a mark. */
	.warn {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		color: var(--text);
	}
	.warn :global(svg) {
		flex: none;
		margin-top: 2px;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.thumb {
		flex: none;
		width: 48px;
		height: 48px;
		padding: 0;
		border: 0;
		border-radius: var(--radius-s);
		overflow: hidden;
		background: var(--surface-2);
		cursor: pointer;
	}
	.thumb img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.what {
		display: grid;
		flex: 1 1 0;
		min-width: 140px;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.what span {
		font: var(--t-label);
		font-weight: 400;
	}
	.note {
		white-space: pre-wrap;
		color: var(--text-strong);
	}
	.acts {
		display: flex;
		flex: none;
	}
	.wide {
		flex: 1 0 100%;
	}
	.add {
		margin: var(--space-4) 0 var(--space-3);
	}
	.staged {
		display: grid;
		gap: var(--space-3);
		margin: var(--space-4) 0;
	}
	.one {
		display: grid;
		gap: var(--space-1);
		max-width: 480px;
	}
	label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.who {
		color: var(--text-2);
		margin-top: 0;
	}
	@media (max-width: 767px) {
		.one {
			max-width: none;
		}
	}
</style>
