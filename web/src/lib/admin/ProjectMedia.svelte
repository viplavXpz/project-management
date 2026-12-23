<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { filesText, keptLine, mediaDeletedLine, sizeText } from './project-media';

	/**
	 * An archived project's media, for Admins (`settings.manage`; Plan 8 H5, D15): delete every
	 * file of the project by hand (typed project name), and undo it while the files are not yet
	 * being removed from storage (30 days).
	 */
	type MediaView = components['schemas']['ProjectMediaView'];

	let { project }: { project: { id: string; code: string; name: string; archived: boolean } } = $props();

	const allowed = $derived(
		!!page.data.me?.studio_caps?.includes('settings.manage') && !page.data.me?.preview_of
	);
	const mutator = useMutator();
	let media: MediaView | null = $state(null);
	let open = $state(false);
	let typed = $state('');
	let nameError = $state<string | null>(null);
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

	const matches = $derived(typed.trim().toLowerCase() === project.name.trim().toLowerCase());

	async function remove(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		// Pressable at once; a name that does not match is said under the field (UI audit 23 Dec, no. 76).
		nameError = matches ? null : `Type ${project.name} exactly as it is written here.`;
		if (nameError) return;
		const result = await mutator.run<{ files: number; bytes: number }>(
			() => sendJson(fetch, 'POST', `/api/admin/projects/${project.id}/media/delete`, { confirm_code: project.code }),
			{
				done: (d) => `Deleted ${filesText(d?.files ?? 0)} of ${project.name}. You can restore them for 30 days.`,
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
			{ done: (d) => `Restored ${filesText(d?.files ?? 0)}.`, invalidate: false, fallback: () => heading }
		);
		message = messageOf(result);
		await load();
	}
</script>

{#if allowed && project.archived && media}
	<section class="media" aria-labelledby="project-media-title" data-testid="project-media">
		<h3 id="project-media-title" tabindex="-1" bind:this={heading}>Media</h3>
		<p class="muted">
			{keptLine(media.live_files, media.live_bytes)}
		</p>
		{#if media.deleted}
			<p data-testid="media-deleted-line">{mediaDeletedLine(media.deleted)}</p>
			{#if media.deleted.restorable}
				<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={restore}>
					Restore media
				</button>
			{/if}
		{/if}
		{#if media.live_files > 0}
			<button type="button" class="btn quiet" onclick={() => (open = true)}>Delete this project's media</button>
		{/if}
		<FormMessage {message} />
	</section>

	<Dialog bind:open title="Delete the media of {project.name}?" size="sm" dismissible={!mutator.busy}>
		<form onsubmit={remove} novalidate>
			<p>
				Every review file, final and brief of this project is deleted ({filesText(media.live_files)},
				{sizeText(media.live_bytes)}). Its history, comments and decisions stay.
			</p>
			<p class="muted">
				You can restore the files here for 30 days. After that they are removed from storage, and
				the storage keeps a safety copy for 30 more days.
			</p>
			<!-- One plain sentence as the label (UI audit 23 Dec, no. 72: the bold name broke it in three). -->
			<div class="fields">
				<Field label="Type the project's name, {project.name}, to confirm" error={nameError}>
					{#snippet children(a)}<input class="input" type="text" autocomplete="off" bind:value={typed} oninput={() => (nameError = null)} {...a.input} data-testid="media-confirm-code" />{/snippet}
				</Field>
			</div>
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Keep the media</button>
				<button type="submit" class="btn danger" aria-disabled={mutator.busy ? 'true' : undefined}>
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
	.fields {
		margin-top: var(--space-3);
	}
</style>
