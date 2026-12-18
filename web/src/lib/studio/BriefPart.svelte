<!--
	The brief on the project's page: the files sent with it (names; the Files tab has them to open
	and download), the ones still being sent after Create, and the note written on Create. The note
	is for the studio only and is changed here by whoever may edit the project.

	Props:
	  projectId   the project
	  files       `data.brief`: the brief's files (null: not readable)
	  note        `data.project.brief_note`
	  canEdit     the reader may change the note: `can.includes('project.edit') && !previewing`
	  archived    nothing changes on an archived project
	  previewing  a preview: no upload, no change
	  sending     bindable: the line for the top of the page while files are on their way
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { BriefFileStudio } from '$lib/media/types';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import BriefUpload from './BriefUpload.svelte';

	let {
		projectId,
		files,
		note,
		canEdit,
		archived = false,
		previewing = false,
		dirty = $bindable(false),
		sending = $bindable('')
	}: {
		projectId: string;
		files: BriefFileStudio[] | null;
		note: string | null | undefined;
		canEdit: boolean;
		archived?: boolean;
		previewing?: boolean;
		/** The note holds text that is not saved. */
		dirty?: boolean;
		/** Bound: '' when nothing is on its way, else "Sending the brief: 2 of 3 files. Keep this page open." */
		sending?: string;
	} = $props();

	const mutator = useMutator();
	const mayEdit = $derived(canEdit && !archived && !previewing);
	const SHOWN = 5;
	const names = $derived((files ?? []).slice(0, SHOWN));
	const more = $derived(Math.max(0, (files ?? []).length - SHOWN));

	let editing = $state(false);
	let text = $state('');
	$effect(() => {
		dirty = editing && text.trim() !== (note ?? '').trim();
	});
	let message = $state('');

	function edit() {
		text = note ?? '';
		message = '';
		editing = true;
	}
	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		if (text.trim() === (note ?? '').trim()) {
			editing = false;
			return;
		}
		const result = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/projects/${projectId}`, { brief_note: text.trim() }), {
			done: text.trim() ? 'Note saved.' : 'Note removed.',
			messages: { invalid_brief_note: 'The note can be up to 2000 characters.' }
		});
		message = messageOf(result);
		if (result.status === 'ok') editing = false;
	}
</script>

<section class="part" id="brief" aria-labelledby="brief-h" data-testid="project-brief">
	<div class="part-head">
		<h2 id="brief-h">Brief</h2>
		<a class="btn quiet small" href="/projects/{encodeURIComponent(projectId)}/files#brief">Brief files</a>
	</div>
	{#if !previewing}<BriefUpload {projectId} bind:sending />{/if}
	{#if names.length > 0}
		<ul class="files" aria-label="Brief files" data-testid="brief-names">
			{#each names as f (f.id)}<li>{f.name}</li>{/each}
		</ul>
		{#if more > 0}<p class="dim">and {more} more</p>{/if}
	{:else if files}
		<p class="dim">No brief files yet.</p>
	{/if}
	{#if editing}
		<form class="ui-form" onsubmit={save} oninput={() => (message = '')} novalidate>
			<Field label="Note about the brief" optional width="full" hint="For the studio only.">
				{#snippet children(a)}<textarea class="input" rows="3" maxlength="2000" bind:value={text} {...a.input}></textarea>{/snippet}
			</Field>
			<FormMessage {message} />
			<div class="actions">
				<button type="submit" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined}>Save note</button>
				<button type="button" class="btn quiet small" onclick={() => (editing = false)}>Cancel</button>
			</div>
		</form>
	{:else}
		<div class="note" data-testid="brief-note">
			{#if note}
				<p>{note}</p>
				<p class="dim">For the studio only.</p>
			{:else if mayEdit}
				<p class="dim">No note about the brief.</p>
			{/if}
			{#if mayEdit}
				<div><button type="button" class="btn quiet small" onclick={edit}>{note ? 'Change the note' : 'Add a note'}</button></div>
			{/if}
		</div>
	{/if}
</section>

<style>
	.part {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		margin: 0 0 var(--space-6);
	}
	.part-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: 0;
		max-width: var(--read);
		white-space: pre-line;
		overflow-wrap: anywhere;
		color: var(--text-strong);
	}
	.dim {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* One line of names; the Files tab has the files. */
	.files {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-2);
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.files li {
		overflow-wrap: anywhere;
		color: var(--text-strong);
	}
	.files li:not(:last-child)::after {
		content: ',';
	}
	.note {
		display: grid;
		gap: var(--space-2);
	}
	form {
		display: grid;
		gap: var(--space-3);
		max-width: 32rem;
	}
	.actions {
		display: flex;
		gap: var(--space-3);
	}
</style>
