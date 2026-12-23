<!--
	One version in the side panel: how it is shared (ShareBar), its items with Replace, Remove, a
	new name and Re-process, files to carry over from the version before, an uploaded file no
	version holds yet, and the comments it addresses. Adding files is AddFiles on the page (it
	keeps uploading when this panel closes), not an uploader in here.
-->
<script lang="ts">
	import { sendJson, postJson } from '$lib/api/client';
	import { flagSentences } from '$lib/admin/errors';
	import AddressesPicker from '$lib/review/AddressesPicker.svelte';
	import { fetchManifest } from '$lib/media/manifest';
	import { formatBytes } from '$lib/media/format';
	import type { ItemStudio, SlotView, VersionStudio } from '$lib/media/types';
	import type { StudioMilestone } from '$lib/project/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { uploadActivity } from '$lib/upload/activity.svelte';
	import AttachUploaded from './AttachUploaded.svelte';
	import ShareBar from './ShareBar.svelte';
	import SlotNameEditor from './SlotNameEditor.svelte';
	import {
		carryCandidates,
		currentExrView,
		EXR_VIEWS,
		fileStatus,
		isExr,
		listTitle,
		type MilestoneKind,
		type VersionActions
	} from './versions';

	let {
		projectId,
		version,
		milestone,
		siblings,
		allVersions,
		slots,
		actions,
		canManageSlots,
		projectWatermark,
		company,
		sharing = null,
		holdsShare = false,
		me = '',
		onreplace
	}: {
		projectId: string;
		version: VersionStudio;
		milestone: StudioMilestone;
		/** Every version of the same milestone. */
		siblings: VersionStudio[];
		allVersions: VersionStudio[];
		slots: SlotView[];
		actions: VersionActions;
		canManageSlots: boolean;
		projectWatermark: boolean | null;
		company: string;
		sharing?: { qcRequired: boolean; shareBy: 'artist' | 'lead' } | null;
		holdsShare?: boolean;
		me?: string;
		onreplace: (item: ItemStudio) => void;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});
	let exrView = $state<Record<string, string>>({});
	let thumbs = $state<Record<string, string | null>>({});
	let carryMessage = $state('');
	const carry = $derived(carryCandidates(version, siblings));
	const arriving = $derived(uploadActivity.get(version.id));

	function holders(): Map<string, VersionStudio[]> {
		const out = new Map<string, VersionStudio[]>();
		for (const v of siblings) for (const i of v.items) out.set(i.slot_id, [...(out.get(i.slot_id) ?? []), v]);
		return out;
	}
	function seenIn(slotId: string): string[] {
		return (holders().get(slotId) ?? [])
			.filter((v) => v.ever_shared || !!v.released_at)
			.map((v) => (v.kind === 'final' ? `Final version ${v.number}` : listTitle(v)));
	}

	async function removeItem(item: ItemStudio) {
		messages[item.id] = '';
		const ok = await confirmAction({
			title: `Remove ${item.slot_name} from ${listTitle(version)}?`,
			body: 'The item is taken out of this version only. Its file stays in the project’s history, and earlier versions keep it.',
			confirmLabel: 'Remove item',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/versions/${version.id}/items/${item.slot_id}`),
			{ done: `${item.slot_name} removed from ${listTitle(version)}.` }
		);
		messages[item.id] = messageOf(result, { confirmed: true });
	}

	async function reprocess(item: ItemStudio) {
		messages[item.id] = '';
		const body = isExr(item.file) ? { exr_view: exrView[item.id] ?? currentExrView(item.file) } : {};
		const result = await mutator.run(
			() => postJson(fetch, `/api/projects/${projectId}/files/${item.file.id}/reprocess`, body),
			{ done: `${item.slot_name} is being prepared again. The current preview stays until the new one is ready.` }
		);
		messages[item.id] = messageOf(result);
	}

	async function carryOver(c: { slotId: string; slotName: string; fromVersionId: string; fromTitle: string }) {
		carryMessage = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'PUT', `/api/projects/${projectId}/versions/${version.id}/items/${c.slotId}`, {
					carry_from_version_id: c.fromVersionId
				}),
			{ done: `${c.slotName} carried over from ${c.fromTitle} into ${listTitle(version)}.` }
		);
		carryMessage = messageOf(result);
	}

	/** A thumbnail from the file's signed manifest, fetched once the row scrolls into view. */
	function thumb(node: HTMLElement, fileId: string) {
		let io: IntersectionObserver | null = null;
		const load = (id: string) => {
			thumbs[id] = null;
			fetchManifest(fetch, projectId, id)
				.then((m) => {
					thumbs[id] = m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null;
				})
				.catch(() => {});
		};
		const watch = (id: string) => {
			io?.disconnect();
			io = null;
			if (!id || id in thumbs) return;
			if (typeof IntersectionObserver === 'undefined') return load(id);
			io = new IntersectionObserver((entries) => {
				if (entries.some((e) => e.isIntersecting)) {
					io?.disconnect();
					load(id);
				}
			});
			io.observe(node);
		};
		watch(fileId);
		return { update: watch, destroy: () => io?.disconnect() };
	}

	const KIND_SHORT: Record<string, string> = { video: 'Video', image: 'Image', model: '3D', document: 'File' };
	const mKind = $derived(milestone.kind as MilestoneKind);
</script>

<div class="details" data-testid="version-editor">
	{#if version.kind === 'review'}
		<!-- The panel swaps versions in place: what one share came to never stands on another version. -->
		{#key version.id}<ShareBar {projectId} {version} {actions} {projectWatermark} {company} {sharing} {holdsShare} {me} internal={milestone.kind === 'internal'} milestoneName={milestone.name} />{/key}
	{/if}
	{#if arriving}<p class="hint" role="status">{arriving.label}</p>{/if}

	{#if version.items.length === 0}
		<p class="muted">No items yet. Use Add files on {milestone.name}.</p>
	{:else}
		<ul class="items">
			{#each version.items as item (item.slot_id)}
				{@const st = fileStatus(item.file)}
				<li class="item" data-testid="version-item" data-status={item.file.status}>
					<span class="thumb" aria-hidden="true" use:thumb={item.file.status === 'ready' ? item.file.id : ''}>
						{#if thumbs[item.file.id]}
							<img src={thumbs[item.file.id]} alt="" crossorigin="anonymous" loading="lazy" />
						{:else}
							{KIND_SHORT[item.file.media_kind] ?? 'File'}
						{/if}
					</span>
					<div class="item-body">
						<p class="item-name">
							<strong>{item.slot_name}</strong>
							{#if item.carried_from_version_id}
								{@const from = allVersions.find((o) => o.id === item.carried_from_version_id)}
								<span class="muted" data-testid="carried-badge">Carried over{from ? ` from ${listTitle(from)}` : ''}</span>
							{/if}
						</p>
						<p class="muted file-line">{item.file.original_name}, {formatBytes(item.file.size_bytes)}</p>
						<p class="status tone-{st.tone}" data-testid="item-status">
							{st.label}{#if st.reason}<span>: {st.reason}</span>{/if}
						</p>
						{#if item.file.flags.length > 0}
							<div class="muted flags">
								{#each flagSentences(item.file.flags) as sentence (sentence)}<p>{sentence}</p>{/each}
							</div>
						{/if}
						<div class="item-actions">
							{#if actions.edit}
								<button type="button" class="btn quiet small" onclick={() => onreplace(item)} data-testid="replace-file">
									Replace file<span class="sr-only"> of {item.slot_name}</span>
								</button>
								<button type="button" class="btn quiet small danger-link" aria-disabled={waiting} onclick={() => removeItem(item)}>
									Remove<span class="sr-only"> {item.slot_name} from {listTitle(version)}</span>
								</button>
							{/if}
							{#if canManageSlots}
								<SlotNameEditor
									{projectId}
									milestoneId={milestone.id}
									slot={{ id: item.slot_id, name: item.slot_name }}
									sharedIn={seenIn(item.slot_id)}
									taken={slots.filter((o) => o.id !== item.slot_id).map((o) => o.name)}
								/>
							{/if}
							{#if actions.reprocess && (item.file.status === 'ready' || item.file.status === 'failed')}
								{#if isExr(item.file)}
									<div class="exr" data-testid="exr-view">
										<span>Colour view</span>
										<Select
											label="Colour view of {item.slot_name}"
											value={exrView[item.id] ?? currentExrView(item.file)}
											options={EXR_VIEWS.map((view) => ({ value: view.value, label: view.label }))}
											onValueChange={(v) => (exrView[item.id] = v)}
										/>
									</div>
								{/if}
								<button type="button" class="btn quiet small" aria-disabled={waiting} onclick={() => reprocess(item)} data-testid="reprocess">
									{item.file.status === 'failed' ? 'Try again' : 'Prepare again'}<span class="sr-only">{item.file.status === 'failed' ? ' preparing' : ''} {item.slot_name}</span>
								</button>
							{/if}
						</div>
						<FormMessage message={messages[item.id] ?? ''} />
					</div>
				</li>
			{/each}
		</ul>
	{/if}

	{#if actions.edit && carry.length > 0}
		<div class="carry">
			<p class="muted">Keep an item from an earlier version without uploading it again:</p>
			<ul>
				{#each carry as c (c.slotId)}
					<li>
						<button type="button" class="btn quiet" aria-disabled={waiting} onclick={() => carryOver(c)} data-testid="carry-over">
							Same as {c.fromTitle}: {c.slotName}
						</button>
					</li>
				{/each}
			</ul>
			<FormMessage message={carryMessage} />
		</div>
	{/if}
	{#if actions.edit}
		<AttachUploaded {projectId} {version} {slots} purpose={version.kind === 'final' ? 'final' : 'review'} />
	{/if}
	{#if version.kind === 'review' && mKind !== 'internal'}
		<AddressesPicker {projectId} versionId={version.id} />
	{/if}
</div>

<style>
	.details {
		display: grid;
		gap: var(--space-5);
		min-width: 0;
	}
	.items,
	.carry ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-4);
	}
	.carry ul {
		gap: var(--space-2);
	}
	.carry p,
	.hint {
		margin: 0;
	}
	.item {
		display: grid;
		grid-template-columns: 88px minmax(0, 1fr);
		gap: var(--space-3);
		align-items: start;
	}
	.thumb {
		width: 88px;
		aspect-ratio: 16 / 9;
		border-radius: var(--radius-input);
		background: var(--surface-3);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		color: var(--text-2);
		font: var(--t-label);
	}
	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.item-body {
		display: grid;
		gap: 2px;
		min-width: 0;
	}
	.item-body p {
		margin: 0;
	}
	.item-name {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: baseline;
	}
	.status {
		font-weight: 600;
	}
	.status span {
		font-weight: 400;
	}
	.tone-ok {
		color: var(--success);
	}
	.tone-busy {
		color: var(--warning);
	}
	.tone-bad {
		color: var(--danger);
	}
	/* Wrapped buttons keep a gap between their rows: their edges touched (UI audit 23 Dec, 68). */
	.item-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.exr {
		display: inline-grid;
		gap: 2px;
		color: var(--text-2);
	}
	.exr :global(.ui-field) {
		width: auto;
		min-width: 12rem;
		max-width: 100%;
	}
	.flags p {
		margin: 0;
	}
	.danger-link {
		color: var(--danger);
	}
</style>
