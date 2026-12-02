<script lang="ts">
	/**
	 * The client's brief files: one line each, with Download, a picture to open for images, and
	 * Remove for one's own. Adding: choose or drop, say what each is when it helps, add. A note is
	 * fixed once the file is there (the studio reads it), so it is asked before.
	 */
	import { onDestroy, tick, untrack } from 'svelte';
	import { beforeNavigate, invalidateAll } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import { fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import type { BriefFileClient, MediaManifest } from '$lib/media/types';
	import { kindLabel, thumbnailSource } from '$lib/project/files';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { DOWNLOAD, UPLOAD } from '$lib/ui/icons';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { createUploader } from '$lib/upload/client.svelte';
	import { guardNavigation } from '$lib/upload/leave';
	import { acceptFor } from '$lib/upload/plan';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import UploadList from '$lib/upload/UploadList.svelte';
	import { downloadFile } from './download';

	let { id, files, canUpload, archived, readOnly }: {
		id: string;
		files: BriefFileClient[];
		canUpload: boolean;
		archived: boolean;
		/** A preview: looking only. */
		readOnly: boolean;
	} = $props();

	const m = useMutator();
	const uid = $props.id();
	const busy = $derived(m.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});

	// ---- The list ----
	let thumbs = $state<Record<string, string>>({});
	const asked = new Set<string>();
	$effect(() => {
		for (const f of files) {
			if (!f.ready || f.media_kind !== 'image' || asked.has(f.id)) continue;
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

	async function download(f: BriefFileClient) {
		messages[f.id] = '';
		messages[f.id] = await downloadFile(m, id, f.id);
	}

	async function remove(f: BriefFileClient) {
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
	<h2 id="brief-h" tabindex="-1">Brief</h2>
	{#if files.length === 0}
		<p class="empty" data-testid="brief-empty">{canUpload ? 'No files yet. Add your brief, logos and references.' : 'No files yet.'}</p>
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
						<span>{kindLabel(f.media_kind)}, {formatBytes(f.size_bytes)}, {f.uploaded_by_name}, {rowDay(istToday(new Date(f.uploaded_at)))}</span>
						{#if f.note}<span class="note"><span class="sr-only">Note: </span>{f.note}</span>{/if}
						{#if !f.ready}<span>Still being checked</span>{/if}
					</div>
					<div class="acts">
						{#if !readOnly}
							<button type="button" class="btn icon" aria-disabled={busy} aria-label="Download {f.name}" onclick={() => download(f)}
								><Icon path={DOWNLOAD} /></button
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
			<button type="button" class="btn quiet add" bind:this={choose} onclick={() => input?.click()}><Icon path={UPLOAD} />Add files</button>
		{/if}
		<input bind:this={input} type="file" multiple accept={acceptFor('brief')} hidden data-testid="upload-input" onchange={(e) => picked(e.currentTarget.files)} />
		<UploadList bind:this={list} {uploader} level={3} fallback={() => choose} />
		<p class="sr-only" role="status" data-testid="upload-announcer">{uploader.announcement}</p>
	{:else if archived}
		<p>This project is archived, so no new files can be added.</p>
	{/if}
	<p class="who">Everyone on this project can see and download these.</p>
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
	p {
		margin: var(--space-3) 0;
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
