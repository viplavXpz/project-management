<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import BriefList from '$lib/project/BriefList.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import Uploader from '$lib/upload/Uploader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	// One save at a time for the whole page.
	provideMutator();

	let note = $state('');
	const noteText = $derived(note.trim() === '' ? null : note.trim());
</script>

<svelte:head>
	<title>{data.side === 'studio' ? 'Files' : 'Brief and references'} · {data.name} · Xperienz</title>
</svelte:head>

{#if data.side === 'studio'}
	<PageHeader title="Files" parent={{ label: data.name, href: `/projects/${data.id}` }} />
{:else}
	<nav class="crumbs" aria-label="Breadcrumb">
		<a href="/projects/{data.id}">{data.name}</a>
		<span aria-hidden="true">›</span>
		<span aria-current="page">Brief and references</span>
	</nav>

	<h1>Brief and references</h1>
	<p class="muted intro">
		{#if data.side === 'client'}
			Share your brief, references, logos and product files with the studio. Everyone on this project can see and
			download them.
		{:else}
			Files from the client and the studio that describe the job: briefs, references, logos, CAD and product files.
		{/if}
	</p>
{/if}

{#if data.previewing}
	<p class="muted" data-testid="preview-note">You're previewing, so files can be viewed but not uploaded, downloaded or removed.</p>
{:else if data.canUpload}
	<!-- P-4: unfinished brief uploads, once, at the top. -->
	<UnfinishedUploads project={data.id} purposes={['brief']} onuploaded={() => void invalidateAll()} />
	<div class="card upload">
		<div class="form-row note">
			<label for="brief-note">Note for the next files (optional)</label>
			<input
				id="brief-note"
				type="text"
				maxlength="300"
				bind:value={note}
				aria-describedby="brief-note-hint"
			/>
			<p id="brief-note-hint" class="hint">
				{data.side === 'client'
					? 'For example "Use the blue logo". The note is saved with the files you add next and cannot be changed later.'
					: 'Saved with the files you add next.'}
				The field is cleared once they start uploading, so a note never carries over to other files by mistake.
			</p>
		</div>
		<Uploader
			project={data.id}
			purpose="brief"
			title="Add brief files"
			level={2}
			note={noteText}
			onstarted={() => (note = '')}
			onuploaded={() => void invalidateAll()}
		/>
		{#if data.side === 'studio'}
			<!-- S-2: brief files are shared reference: the client sees them under their own names. -->
			<p class="hint" data-testid="brief-names-hint">
				Everyone on this project, the client included, sees these files under their own file names. Rename a file
				before uploading it if its name shouldn’t be seen (an artist’s name or an internal number, say).
			</p>
		{/if}
	</div>
{:else if data.archived}
	<p class="muted">This project is archived, so no new files can be added.</p>
{/if}

{#if data.side === 'studio'}
	<p><a href="/projects/{data.id}/delivery">Final files</a></p>
{/if}

<section class="files" aria-labelledby="files-heading">
	<h2 id="files-heading">{data.side === 'studio' ? 'Brief and references' : 'Files'} ({data.files.length})</h2>
	{#key data.id}
		<BriefList
			project={data.id}
			files={data.files}
			side={data.side}
			canEditAnyNote={data.canEditAnyNote}
			archived={data.archived}
			readOnly={data.previewing}
		/>
	{/key}
</section>

<style>
	.crumbs {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		margin-bottom: var(--space-3);
		color: var(--text-2);
	}
	.intro {
		margin: 0 0 var(--space-5);
		max-width: 70ch;
	}
	.upload {
		margin-bottom: var(--space-5);
	}
	.note {
		display: grid;
		gap: var(--space-1);
		margin-bottom: var(--space-4);
		max-width: 36rem;
	}
	.note input {
		font: inherit;
		min-height: 44px;
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
		color: var(--text);
		border: 1px solid var(--border);
	}
	@media (max-width: 480px) {
		.upload {
			padding: var(--space-4);
		}
	}
</style>
