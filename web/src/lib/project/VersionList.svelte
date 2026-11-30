<!--
	The studio's versions, grouped by milestone. Each version shows its studio number and, once
	shown to the client, the client's number ("V3 (client: Version 1) · Shared 2 Dec"), its items
	with thumbnails and their processing state as text and an icon, and the actions the caller
	may take on it. Versions that were never shared can be filled (upload, replace, carry over,
	remove items) and deleted; shared ones are frozen.
-->
<script lang="ts">
	import { sendJson, postJson } from '$lib/api/client';
	import { fetchManifest } from '$lib/media/manifest';
	import { formatBytes } from '$lib/media/format';
	import type { ItemStudio, SlotView, VersionStudio } from '$lib/media/types';
	import type { StudioMilestone } from '$lib/project/types';
	import { KIND_LABEL } from '$lib/format';
	import Uploader from '$lib/upload/Uploader.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import ShareBar from './ShareBar.svelte';
	import VersionEditor from './VersionEditor.svelte';
	import {
		fileStatus,
		isExr,
		studioFullTitle,
		studioTitle,
		versionActions,
		visibilityText,
		type MilestoneKind
	} from './versions';

	let {
		projectId,
		groups,
		versions,
		slots,
		caps,
		archived,
		projectWatermark
	}: {
		projectId: string;
		groups: { milestone: StudioMilestone; versions: VersionStudio[] }[];
		/** Every version on the page (for carrying items over). */
		versions: VersionStudio[];
		slots: Record<string, SlotView[]>;
		caps: ReadonlySet<string>;
		archived: boolean;
		projectWatermark: boolean | null;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});
	let replacing = $state<Record<string, boolean>>({});
	let exrView = $state<Record<string, string>>({});
	let thumbs = $state<Record<string, string | null>>({});

	const canCreate = $derived(caps.has('version.upload') && !archived);

	function siblingsOf(v: VersionStudio): VersionStudio[] {
		return versions.filter((o) => o.milestone_id === v.milestone_id);
	}

	async function createVersion(m: StudioMilestone) {
		messages[m.id] = '';
		const result = await mutator.run<VersionStudio>(
			() => postJson(fetch, `/api/projects/${projectId}/versions`, { milestone_id: m.id, kind: 'review' }),
			{ done: (v) => (v ? `${studioTitle(v)} created on ${m.name}. Add its files below.` : 'Version created.') }
		);
		messages[m.id] = messageOf(result);
	}

	async function removeItem(v: VersionStudio, item: ItemStudio) {
		messages[item.id] = '';
		const ok = await confirmAction({
			title: `Remove ${item.slot_name} from ${studioTitle(v)}?`,
			body: 'The item is taken out of this version only. Its file stays in the project’s history, and earlier versions keep it.',
			confirmLabel: 'Remove item',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/versions/${v.id}/items/${item.slot_id}`),
			{ done: `${item.slot_name} removed from ${studioTitle(v)}.` }
		);
		messages[item.id] = messageOf(result, { confirmed: true });
	}

	async function reprocess(item: ItemStudio) {
		messages[item.id] = '';
		const body = isExr(item.file) ? { exr_view: exrView[item.id] ?? 'standard' } : {};
		const result = await mutator.run(
			() => postJson(fetch, `/api/projects/${projectId}/files/${item.file.id}/reprocess`, body),
			{ done: `${item.slot_name} is being prepared again. The current preview stays until the new one is ready.` }
		);
		messages[item.id] = messageOf(result);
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
			// Only ready files have a preview; each is asked for once.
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
</script>

{#each groups as g (g.milestone.id)}
	{@const mKind = g.milestone.kind as MilestoneKind}
	<section class="milestone card" aria-labelledby="ms-{g.milestone.id}" data-testid="milestone-versions">
		<div class="ms-head">
			<h2 id="ms-{g.milestone.id}">{g.milestone.name}</h2>
			<span class="muted">{KIND_LABEL[mKind]}{mKind === 'internal' ? ' · never shown to the client' : ''}</span>
		</div>
		{#if g.versions.length === 0}
			<p class="muted">No versions yet.</p>
		{/if}
		{#if canCreate && mKind !== 'delivery'}
			<p>
				<button type="button" class="btn secondary" aria-disabled={waiting} onclick={() => createVersion(g.milestone)} data-testid="new-version">
					New version<span class="sr-only"> on {g.milestone.name}</span>
				</button>
			</p>
			<FormMessage message={messages[g.milestone.id] ?? ''} />
		{/if}
		{#if mKind === 'delivery' && g.versions.some((v) => v.kind === 'final')}
			<p class="muted">Final masters are released from <a href="/projects/{projectId}/delivery">Final delivery</a>.</p>
		{/if}

		<ol class="versions">
			{#each g.versions as v (v.id)}
				{@const actions = versionActions(v, { caps, milestoneKind: mKind, archived })}
				<li>
					<article class="version" aria-labelledby="v-{v.id}" data-testid="version-row" data-version={v.number}>
						<header class="v-head">
							<h3 id="v-{v.id}" data-focus-title tabindex="-1">
								{studioFullTitle(v)}{v.label ? ` · ${v.label}` : ''}
							</h3>
							<p class="v-meta">
								<span class="vis" class:shared={v.visibility === 'shared'} data-testid="version-visibility">
									<span aria-hidden="true">{v.visibility === 'shared' ? '●' : '○'}</span>
									{visibilityText(v)}
								</span>
								<span class="muted">· {v.kind === 'final' ? 'Final masters' : 'Review'} · by {v.created_by}</span>
							</p>
							{#if v.items.length > 0}
								<a class="open" href="/projects/{projectId}/versions/{v.id}">
									Open the review page<span class="sr-only"> of {studioTitle(v)}</span>
								</a>
							{/if}
						</header>

						{#if v.items.length === 0}
							<p class="muted">No items yet.</p>
						{:else}
							<ul class="items">
								{#each v.items as item (item.slot_id)}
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
													{@const from = versions.find((o) => o.id === item.carried_from_version_id)}
													<span class="badge" data-testid="carried-badge">Carried over{from ? ` from ${studioTitle(from)}` : ''}</span>
												{/if}
											</p>
											<p class="muted file-line">{item.file.original_name} · {formatBytes(item.file.size_bytes)}</p>
											<p class="status tone-{st.tone}" data-testid="item-status">
												<span aria-hidden="true" class="icon">{st.icon}</span>
												{st.label}{#if st.reason}<span>: {st.reason}</span>{/if}
											</p>
											{#if item.file.flags.length > 0}
												<p class="muted flags">Notes: {item.file.flags.map((f) => f.replace(/_/g, ' ')).join(', ')}</p>
											{/if}
											<div class="item-actions">
												{#if actions.edit}
													<button
														type="button"
														class="link-button"
														aria-expanded={replacing[`${v.id}:${item.slot_id}`] ? 'true' : 'false'}
														onclick={() => (replacing[`${v.id}:${item.slot_id}`] = !replacing[`${v.id}:${item.slot_id}`])}
													>
														{replacing[`${v.id}:${item.slot_id}`] ? 'Close' : 'Replace file'}<span class="sr-only"> of {item.slot_name}</span>
													</button>
													<button type="button" class="link-button danger-link" aria-disabled={waiting} onclick={() => removeItem(v, item)}>
														Remove<span class="sr-only"> {item.slot_name} from {studioTitle(v)}</span>
													</button>
												{/if}
												{#if actions.reprocess && (item.file.status === 'ready' || item.file.status === 'failed')}
													{#if isExr(item.file)}
														<label class="exr">
															<span>Colour view</span>
															<select class="field" bind:value={exrView[item.id]}>
																<option value="standard">Standard (sRGB)</option>
																<option value="aces_sdr">ACES (SDR)</option>
															</select>
														</label>
													{/if}
													<button type="button" class="link-button" aria-disabled={waiting} onclick={() => reprocess(item)} data-testid="reprocess">
														Re-process<span class="sr-only"> {item.slot_name}</span>
													</button>
												{/if}
											</div>
											<FormMessage message={messages[item.id] ?? ''} />
											{#if actions.edit && replacing[`${v.id}:${item.slot_id}`]}
												<Uploader
													project={projectId}
													purpose={v.kind === 'final' ? 'final' : 'review'}
													versionId={v.id}
													slot={{ id: item.slot_id }}
													level={4}
													title={`Replace the file of ${item.slot_name}`}
												/>
											{/if}
										</div>
									</li>
								{/each}
							</ul>
						{/if}

						{#if v.kind === 'review'}
							<ShareBar {projectId} version={v} {actions} {projectWatermark} />
						{/if}
						{#if actions.edit}
							<VersionEditor {projectId} version={v} siblings={siblingsOf(v)} slots={slots[v.milestone_id] ?? []} />
						{/if}
					</article>
				</li>
			{/each}
		</ol>
	</section>
{/each}

<style>
	.milestone {
		display: grid;
		gap: var(--space-3);
		margin-bottom: var(--space-5);
	}
	.ms-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2) var(--space-3);
	}
	.ms-head h2 {
		margin: 0;
	}
	.milestone > p {
		margin: 0;
	}
	ol.versions,
	ul.items {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.version {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-2);
	}
	.v-head {
		display: grid;
		gap: var(--space-1);
	}
	.v-head h3 {
		margin: 0;
	}
	.v-head h3:focus {
		outline: none;
	}
	.v-head h3:focus-visible {
		outline: 2px solid var(--accent);
	}
	.v-meta {
		margin: 0;
	}
	.vis.shared {
		color: var(--client);
		font-weight: 600;
	}
	.open {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--accent);
		justify-self: start;
	}
	.item {
		display: grid;
		grid-template-columns: 96px minmax(0, 1fr);
		gap: var(--space-3);
		align-items: start;
	}
	.thumb {
		width: 96px;
		aspect-ratio: 16 / 9;
		border-radius: 8px;
		background: var(--surface-3);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		color: var(--text-2);
		font-size: 0.8rem;
	}
	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.item-body {
		display: grid;
		gap: 2px;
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
	.badge {
		font-size: 0.8rem;
		padding: 0 var(--space-2);
		border: 1px solid var(--border);
		border-radius: 999px;
		color: var(--text);
	}
	.status {
		font-weight: 600;
	}
	.status span:not(.icon) {
		font-weight: 400;
	}
	.icon {
		display: inline-block;
		min-width: 1.1em;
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
	.item-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-4);
	}
	.exr {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
	}
	.exr .field {
		width: auto;
		min-height: 44px;
	}
	.danger-link {
		color: var(--danger);
	}
	@media (max-width: 480px) {
		.item {
			grid-template-columns: 64px minmax(0, 1fr);
		}
		.thumb {
			width: 64px;
		}
		.version {
			padding: var(--space-3);
		}
	}
</style>
