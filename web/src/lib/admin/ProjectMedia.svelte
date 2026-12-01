<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { formatInstant } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { mediaDeletedLine, sizeText } from './project-media';

	/**
	 * An archived project's media, for Admins (`settings.manage`; Plan 8 H5, D15): delete every
	 * file of the project by hand (typed project code), and undo it while the files are not yet
	 * being removed from storage (30 days).
	 */
	type MediaView = components['schemas']['ProjectMediaView'];

	let { project }: { project: { id: string; code: string; archived: boolean } } = $props();

	const allowed = $derived(
		!!page.data.me?.studio_caps?.includes('settings.manage') && !page.data.me?.preview_of
	);
	const mutator = useMutator();
	let media: MediaView | null = $state(null);
	let open = $state(false);
	let typed = $state('');
	let message = $state('');
	let heading: HTMLElement | undefined = $state();

	async function load() {
		if (!allowed) return;
		try {
			const res = await api(fetch, `/api/admin/projects/${project.id}/media`);
			media = res.ok ? ((await res.json()) as MediaView) : null;
		} catch {
			media = null;
		}
	}
	onMount(load);

	const matches = $derived(typed.trim().toLowerCase() === project.code.trim().toLowerCase());

	async function remove(event: SubmitEvent) {
		event.preventDefault();
		if (!matches || mutator.busy) return;
		const result = await mutator.run<{ files: number; bytes: number }>(
			() => sendJson(fetch, 'POST', `/api/admin/projects/${project.id}/media/delete`, { confirm_code: typed.trim() }),
			{
				done: (d) => `Deleted ${d?.files ?? 0} files of ${project.code}. You can restore them for 30 days.`,
				invalidate: false,
				fallback: () => heading,
				onSettled: (r) => {
					if (r.status === 'ok') {
						open = false;
						typed = '';
					}
				}
			}
		);
		message = messageOf(result, { confirmed: true });
		await load();
	}

	async function restore() {
		if (mutator.busy) return;
		const result = await mutator.run<{ files: number }>(
			() => sendJson(fetch, 'POST', `/api/admin/projects/${project.id}/media/restore`),
			{ done: (d) => `Restored ${d?.files ?? 0} files.`, invalidate: false, fallback: () => heading }
		);
		message = messageOf(result);
		await load();
	}
</script>

{#if allowed && project.archived && media}
	<section class="media" aria-labelledby="project-media-title" data-testid="project-media">
		<h3 id="project-media-title" tabindex="-1" bind:this={heading}>Media</h3>
		<p class="muted">
			{media.live_files === 0
				? 'No media is stored for this project.'
				: `${media.live_files} files (${sizeText(media.live_bytes)}) are kept for this archived project.`}
		</p>
		{#if media.deleted}
			<p data-testid="media-deleted-line">{mediaDeletedLine(media.deleted)}</p>
			{#if media.deleted.restorable}
				<button type="button" class="btn secondary small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={restore}>
					Restore media
				</button>
			{/if}
		{/if}
		{#if media.live_files > 0}
			<button type="button" class="btn danger small" onclick={() => (open = true)}>Delete this project's media</button>
		{/if}
		<FormMessage {message} />
	</section>

	<Dialog bind:open title="Delete the media of {project.code}?" size="sm" dismissible={!mutator.busy}>
		<form onsubmit={remove} novalidate>
			<p>
				Every review file, final and brief of this project is deleted ({media.live_files} files,
				{sizeText(media.live_bytes)}). Its history, comments and decisions stay.
			</p>
			<p class="muted">
				You can restore the files here for 30 days. After that they are removed from storage, and
				the storage keeps a safety copy for 30 more days.
			</p>
			<label>
				Type the project code, <strong>{project.code}</strong>, to confirm
				<input class="field" type="text" autocomplete="off" bind:value={typed} data-testid="media-confirm-code" />
			</label>
			<div class="ui-dialog__actions">
				<button type="button" class="btn secondary" onclick={() => (open = false)}>Keep the media</button>
				<button type="submit" class="btn danger" disabled={!matches} aria-disabled={mutator.busy ? 'true' : undefined}>
					Delete media
				</button>
			</div>
		</form>
	</Dialog>
{/if}

<style>
	.media {
		margin-top: var(--space-4);
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	h3 {
		margin: 0;
	}
	label {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-3);
	}
</style>
