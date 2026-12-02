<!--
	Brief and references: the project's brief files for the studio or the client (D9). Each row
	shows a thumbnail (ready images) or a type icon, the name, who uploaded it ("Studio" or the
	client person's name, as the API words it), the date, the size and the note, with Download
	(a logged POST, then the 5-minute attachment URL), Preview for files with a web rendition,
	and Delete / Edit note only where the API allows them (`can_delete`; notes: studio only).
-->
<script lang="ts">
	import { api, sendJson } from '$lib/api/client';
	import { DOWNLOAD_UNAVAILABLE, clickDownload, saveFromUrl } from '$lib/media/download';
	import { flagSentences } from '$lib/admin/errors';
	import { formatInstant } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import { fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import type { BriefFileClient, BriefFileStudio, DownloadLink, MediaManifest } from '$lib/media/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { downloadPath, finalStatusText, kindLabel, thumbnailSource } from './files';

	let {
		project,
		files,
		side,
		canEditAnyNote = false,
		archived = false,
		readOnly = false
	}: {
		project: string;
		files: (BriefFileStudio | BriefFileClient)[];
		side: 'studio' | 'client';
		/** Studio with `project.edit`: may change anyone's note. */
		canEditAnyNote?: boolean;
		archived?: boolean;
		/** Preview-as: viewing only (downloads are logged actions and refused too). */
		readOnly?: boolean;
	} = $props();

	interface Row {
		id: string;
		name: string;
		kind: string;
		size: number;
		note: string | null;
		who: string;
		fromClient: boolean | null;
		at: string;
		ready: boolean;
		status: string | null;
		canDelete: boolean;
		canEditNote: boolean;
		/** A web preview exists: only brief images get one (a thumbnail, P-9). */
		canPreview: boolean;
		flags: string[];
	}

	const rows = $derived<Row[]>(
		files.map((f) => {
			const studio = 'status' in f ? (f as BriefFileStudio) : null;
			return {
				id: f.id,
				name: f.name,
				kind: f.media_kind,
				size: f.size_bytes,
				note: f.note ?? null,
				who: f.uploaded_by_name,
				fromClient: studio ? studio.from_client : null,
				at: f.uploaded_at,
				ready: studio ? studio.status === 'ready' : (f as BriefFileClient).ready,
				status: studio ? finalStatusText(studio.status, studio.failure_code) : null,
				canDelete: f.can_delete && !readOnly && !archived,
				canPreview:
					f.media_kind === 'image' &&
					(studio ? studio.status === 'ready' && !studio.flags.includes('thumbnail_failed') : (f as BriefFileClient).ready),
				flags: studio?.flags ?? [],
				// Clients' notes are fixed at upload (`brief_note_locked`); the studio edits its own
				// or, with project.edit, anyone's.
				canEditNote: side === 'studio' && !archived && !readOnly && (f.mine || canEditAnyNote)
			};
		})
	);

	const mutator = useMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});
	let thumbs = $state<Record<string, string>>({});
	let editing = $state<string | null>(null);
	let draft = $state('');

	// Thumbnails for ready images (signed URLs, fetched in the browser only, once per file).
	const requested = new Set<string>();
	$effect(() => {
		for (const r of rows) {
			if (!r.ready || r.kind !== 'image' || requested.has(r.id)) continue;
			requested.add(r.id);
			void fetchManifest(fetch, project, r.id)
				.then((m) => {
					const url = thumbnailSource(m);
					if (url) thumbs[r.id] = url;
				})
				.catch(() => {
					// No thumbnail: the type icon stays.
				});
		}
	});

	// Preview: one file on stage at a time, its manifest kept fresh.
	let previewing = $state<string | null>(null);
	let manifest = $state<MediaManifest | null>(null);
	let previewProblem = $state('');
	let handle: ManifestHandle | null = null;
	$effect(() => {
		const f = previewing;
		manifest = null;
		previewProblem = '';
		if (!f) return;
		let cancelled = false;
		void loadManifest(fetch, project, f, { onChange: (m) => (manifest = m) })
			.then((h) => {
				if (cancelled) return h.dispose();
				handle = h;
				manifest = h.current;
			})
			.catch(() => (previewProblem = 'The preview could not be loaded. Try again in a moment.'));
		return () => {
			cancelled = true;
			handle?.dispose();
			handle = null;
		};
	});

	function icon(kind: string): string {
		return kind === 'video' ? '▶' : kind === 'image' ? '▣' : kind === 'model' ? '◆' : '▤';
	}

	async function download(row: Row) {
		messages[row.id] = '';
		let unavailable = false;
		const result = await mutator.run<DownloadLink>(
			() => api(fetch, downloadPath(project, row.id), { method: 'POST' }),
			{
				invalidate: false,
				onOk: async (link) => {
					// CLIENT-10: probed first, then saved as an attachment; the page never navigates away.
					if (link?.url && (await saveFromUrl(link.url, { fetch, open: clickDownload })) === 'unavailable')
						unavailable = true;
				}
			}
		);
		messages[row.id] = unavailable ? DOWNLOAD_UNAVAILABLE : messageOf(result);
	}

	async function remove(row: Row) {
		messages[row.id] = '';
		const ok = await confirmAction({
			title: `Remove ${row.name}?`,
			body: 'It disappears from the brief for everyone on this project. This cannot be undone here.',
			confirmLabel: 'Remove file',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() => api(fetch, `/api/projects/${encodeURIComponent(project)}/brief/${encodeURIComponent(row.id)}`, { method: 'DELETE' }),
			{ done: `${row.name} removed.` }
		);
		messages[row.id] = messageOf(result, { confirmed: true });
	}

	function startEdit(row: Row) {
		editing = row.id;
		draft = row.note ?? '';
		messages[row.id] = '';
	}

	async function saveNote(row: Row) {
		messages[row.id] = '';
		const note = draft.trim();
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'PATCH', `/api/projects/${encodeURIComponent(project)}/brief/${encodeURIComponent(row.id)}`, {
					note: note === '' ? null : note
				}),
			{
				done: 'Note saved.',
				onSettled: (r) => {
					if (r.status === 'ok') editing = null;
				}
			}
		);
		messages[row.id] = messageOf(result);
	}
</script>

{#if rows.length === 0}
	<p class="muted" data-testid="brief-empty">No brief files yet.</p>
{:else}
	<ul class="briefs" aria-label="Brief files">
		{#each rows as row (row.id)}
			<li class="row-card brief" data-testid="brief-row">
				<div class="thumb" aria-hidden="true">
					{#if thumbs[row.id]}
						<img src={thumbs[row.id]} alt="" crossorigin="anonymous" loading="lazy" />
					{:else}
						<span class="icon">{icon(row.kind)}</span>
					{/if}
				</div>
				<div class="main">
					<h3 class="name" data-focus-title>{row.name}</h3>
					<p class="facts muted">
						<span>{kindLabel(row.kind)}</span> ·
						<span>{formatBytes(row.size)}</span> ·
						<!-- QA3-9: the space before "(client)" is an expression, so Svelte keeps it. -->
						<span>{row.who}{#if row.fromClient}<span class="client-tag">{' (client)'}</span>{/if}</span> ·
						<span>{formatInstant(row.at)}</span>
					</p>
					{#if row.status && !row.ready}
						<p class="status">{row.status}</p>
					{/if}
					{#each flagSentences(row.flags) as sentence (sentence)}
						<p class="status muted">{sentence}</p>
					{/each}
					{#if editing === row.id}
						<form
							class="note-form"
							onsubmit={(e) => {
								e.preventDefault();
								void saveNote(row);
							}}
						>
							<label for="note-{row.id}">Note for {row.name}</label>
							<textarea id="note-{row.id}" bind:value={draft} maxlength="300" rows="2"></textarea>
							<div class="actions">
								<button class="btn small" type="submit" aria-disabled={busy}>Save note</button>
								<button class="btn secondary small" type="button" onclick={() => (editing = null)}>Cancel</button>
							</div>
						</form>
					{:else if row.note}
						<p class="note"><span class="sr-only">Note: </span>{row.note}</p>
					{/if}
					<div class="actions">
						{#if !readOnly}
							<button
								class="btn secondary small"
								type="button"
								aria-disabled={busy}
								aria-describedby={messages[row.id] ? `msg-${row.id}` : undefined}
								onclick={() => download(row)}
							>
								Download <span class="sr-only">{row.name}</span>
							</button>
						{/if}
						{#if row.canPreview}
							<button
								class="btn secondary small"
								type="button"
								aria-expanded={previewing === row.id}
								aria-controls="preview-{row.id}"
								onclick={() => (previewing = previewing === row.id ? null : row.id)}
							>
								{previewing === row.id ? 'Close preview' : 'Preview'}
								<span class="sr-only">{row.name}</span>
							</button>
						{/if}
						{#if row.canEditNote && editing !== row.id}
							<button class="btn secondary small" type="button" onclick={() => startEdit(row)}>
								{row.note ? 'Edit note' : 'Add note'} <span class="sr-only">for {row.name}</span>
							</button>
						{/if}
						{#if row.canDelete}
							<button class="btn secondary small" type="button" aria-disabled={busy} onclick={() => remove(row)}>
								Remove <span class="sr-only">{row.name}</span>
							</button>
						{/if}
					</div>
					<FormMessage message={messages[row.id] ?? ''} id="msg-{row.id}" />
					{#if previewing === row.id}
						<div class="preview" id="preview-{row.id}">
							{#if manifest}
								<MediaStage {manifest} label={row.name} refresh={() => handle?.refresh() ?? Promise.resolve()} />
							{:else if previewProblem}
								<p class="error-text">{previewProblem}</p>
							{:else}
								<p class="muted" role="status">Loading the preview…</p>
							{/if}
						</div>
					{/if}
				</div>
			</li>
		{/each}
	</ul>
{/if}

<style>
	.briefs {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.brief {
		display: flex;
		gap: var(--space-4);
		align-items: flex-start;
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-4);
	}
	.thumb {
		flex: 0 0 64px;
		width: 64px;
		height: 64px;
		border-radius: var(--radius-input);
		background: var(--surface-3);
		display: grid;
		place-items: center;
		overflow: hidden;
	}
	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.icon {
		font-size: 1.6rem;
		color: var(--text-2);
	}
	.main {
		flex: 1;
	}
	.name {
		font-size: 15px;
		margin: 0;
	}
	.facts,
	.status,
	.note {
		margin: var(--space-1) 0 0;
	}
	.client-tag {
		color: var(--client);
	}
	.note {
		white-space: pre-wrap;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.note-form {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.note-form textarea {
		width: 100%;
		font: inherit;
		background: var(--surface-2);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		padding: var(--space-2) var(--space-3);
	}
	.preview {
		margin-top: var(--space-3);
	}
	@media (max-width: 480px) {
		.thumb {
			flex-basis: 48px;
			width: 48px;
			height: 48px;
		}
	}
</style>
