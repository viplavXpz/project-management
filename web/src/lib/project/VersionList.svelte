<!--
	The studio's versions, grouped by milestone. Each version shows its studio number and, once
	shown to the client, the client's number ("V3 (client: Version 1) · Shared 2 Dec"), its items
	with thumbnails and their processing state as text and an icon, and the actions the caller
	may take on it. Versions that were never shared can be filled (upload, replace, carry over,
	remove items) and deleted; shared ones are frozen.
-->
<script lang="ts">
	import { sendJson, postJson } from '$lib/api/client';
	import { flagSentences } from '$lib/admin/errors';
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
	import SlotNameEditor from './SlotNameEditor.svelte';
	import VersionEditor from './VersionEditor.svelte';
	import {
		currentExrView,
		EXR_VIEWS,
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
		projectWatermark,
		readOnly = false
	}: {
		projectId: string;
		groups: { milestone: StudioMilestone; versions: VersionStudio[] }[];
		/** Every version on the page (for carrying items over). */
		versions: VersionStudio[];
		slots: Record<string, SlotView[]>;
		caps: ReadonlySet<string>;
		archived: boolean;
		projectWatermark: boolean | null;
		/** A preview-as session: viewing only (P-15). */
		readOnly?: boolean;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});
	let replacing = $state<Record<string, boolean>>({});
	/** Replace uploaders still sending a file: they stay open (F-3). */
	let replaceBusy = $state<Record<string, boolean>>({});
	let exrView = $state<Record<string, string>>({});
	let thumbs = $state<Record<string, string | null>>({});

	const canCreate = $derived(caps.has('version.upload') && !archived && !readOnly);
	/** Renaming and removing a milestone's items (`version.upload`, like the API). */
	const canManageSlots = $derived(caps.has('version.upload') && !archived && !readOnly);

	function siblingsOf(v: VersionStudio): VersionStudio[] {
		return versions.filter((o) => o.milestone_id === v.milestone_id);
	}

	/** The newest review version of a milestone that has items: what "New version from" copies. */
	function copySource(g: { versions: VersionStudio[] }): VersionStudio | null {
		return (
			g.versions
				.filter((v) => v.kind === 'review' && v.items.length > 0)
				.sort((a, b) => b.number - a.number)[0] ?? null
		);
	}

	/**
	 * A new review version, empty or starting with every item of `from` (the same files,
	 * carried over: P-5, fix contract 3). If the API made it empty although items were asked for,
	 * the page says so rather than pretending they were copied.
	 */
	async function createVersion(m: StudioMilestone, from: VersionStudio | null = null) {
		messages[m.id] = '';
		const body: Record<string, unknown> = { milestone_id: m.id, kind: 'review' };
		if (from) body.copy_items_from = from.id;
		const result = await mutator.run<VersionStudio>(() => postJson(fetch, `/api/projects/${projectId}/versions`, body), {
			done: (v) => {
				if (!v) return 'Version created.';
				if (from) {
					return v.items.length > 0
						? `${studioTitle(v)} created on ${m.name} with the ${v.items.length === 1 ? 'item' : `${v.items.length} items`} of ${studioTitle(from)}. Replace the ones that changed.`
						: `${studioTitle(v)} created on ${m.name}, but empty: the items of ${studioTitle(from)} were not copied. Carry them over below.`;
				}
				return `${studioTitle(v)} created on ${m.name}. Add its files below.`;
			}
		});
		messages[m.id] = messageOf(result);
	}

	/** Remove an item from the milestone altogether (only one no version holds, P-1). */
	async function removeSlot(m: StudioMilestone, slot: SlotView) {
		messages[`slot-${slot.id}`] = '';
		const ok = await confirmAction({
			title: `Remove the item ${slot.name}?`,
			body: `It is no longer offered on ${m.name}. No version holds it, so nothing else changes.`,
			confirmLabel: 'Remove item',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'DELETE',
					`/api/projects/${encodeURIComponent(projectId)}/milestones/${encodeURIComponent(m.id)}/slots/${encodeURIComponent(slot.id)}`
				),
			{ done: `${slot.name} removed from ${m.name}.` }
		);
		messages[`slot-${slot.id}`] = messageOf(result, { confirmed: true });
	}

	/** The versions of a milestone holding each of its items. */
	function holders(g: { versions: VersionStudio[] }): Map<string, VersionStudio[]> {
		const out = new Map<string, VersionStudio[]>();
		for (const v of g.versions) {
			for (const i of v.items) out.set(i.slot_id, [...(out.get(i.slot_id) ?? []), v]);
		}
		return out;
	}

	/** Titles of versions holding `slotId` that the client has seen (renaming changes them too). */
	function seenIn(g: { versions: VersionStudio[] }, slotId: string): string[] {
		return (holders(g).get(slotId) ?? [])
			.filter((v) => v.ever_shared || !!v.released_at)
			.map((v) => (v.kind === 'final' ? `Final version ${v.number}` : studioTitle(v)));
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
		const body = isExr(item.file) ? { exr_view: exrView[item.id] ?? currentExrView(item.file) } : {};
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
			{@const source = copySource(g)}
			<p class="create">
				<button type="button" class="btn secondary" aria-disabled={waiting} onclick={() => createVersion(g.milestone)} data-testid="new-version">
					New version<span class="sr-only">{' '}on {g.milestone.name}</span>
				</button>
				{#if source}
					<button
						type="button"
						class="btn secondary"
						aria-disabled={waiting}
						onclick={() => createVersion(g.milestone, source)}
						data-testid="new-version-from"
					>
						New version from {studioTitle(source)}<span class="sr-only">{' '}on {g.milestone.name}</span>
					</button>
				{/if}
			</p>
			{#if source}
				<p class="hint">“New version from {studioTitle(source)}” starts with all its items, so you only replace the files that changed.</p>
			{/if}
			<FormMessage message={messages[g.milestone.id] ?? ''} />
		{/if}
		{#if mKind === 'delivery'}
			<!-- P-15: always point to where finals are made, not only once one exists. -->
			<p class="muted">
				Final masters are uploaded, checked and released to the client from
				<a href="/projects/{projectId}/delivery" data-testid="delivery-link">Final delivery</a>.
			</p>
		{/if}
		{#if canManageSlots && (slots[g.milestone.id]?.length ?? 0) > 0}
			{@const held = holders(g)}
			{@const msSlots = slots[g.milestone.id] ?? []}
			<details class="slots" data-testid="milestone-items">
				<summary>Items of {g.milestone.name} ({msSlots.length})</summary>
				<p class="hint">The client sees these names on every version that holds the item. An item no version holds can be removed.</p>
				<ul>
					{#each msSlots as s (s.id)}
						{@const users = held.get(s.id) ?? []}
						<li class="slot-row" data-testid="milestone-item">
							<span class="slot-name">{s.name}</span>
							<span class="muted">
								{users.length === 0 ? 'In no version' : `In ${users.map((v) => studioTitle(v)).join(', ')}`}
							</span>
							<span class="slot-actions">
								<SlotNameEditor
									{projectId}
									milestoneId={g.milestone.id}
									slot={s}
									sharedIn={seenIn(g, s.id)}
									taken={msSlots.filter((o) => o.id !== s.id).map((o) => o.name)}
								/>
								{#if users.length === 0}
									<button type="button" class="link-button danger-link" aria-disabled={waiting} onclick={() => removeSlot(g.milestone, s)}>
										Remove<span class="sr-only">{' '}the item {s.name}</span>
									</button>
								{/if}
							</span>
							<FormMessage message={messages[`slot-${s.id}`] ?? ''} />
						</li>
					{/each}
				</ul>
			</details>
		{/if}

		<ol class="versions">
			{#each g.versions as v (v.id)}
				{@const actions = versionActions(v, { caps, milestoneKind: mKind, archived, readOnly })}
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
									Open the review page<span class="sr-only">{' '}of {studioTitle(v)}</span>
								</a>
							{/if}
						</header>

						{#if v.items.length === 0}
							<p class="muted">No items yet.</p>
						{:else}
							<ul class="items">
								{#each v.items as item (item.slot_id)}
									{@const st = fileStatus(item.file)}
									{@const rkey = `${v.id}:${item.slot_id}`}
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
												<!-- P-12: what each flag means, never its code. -->
												<div class="muted flags">
													{#each flagSentences(item.file.flags) as sentence (sentence)}
														<p>{sentence}</p>
													{/each}
												</div>
											{/if}
											<div class="item-actions">
												{#if actions.edit}
													<button
														type="button"
														class="link-button"
														aria-expanded={replacing[rkey] ? 'true' : 'false'}
														aria-disabled={replacing[rkey] && replaceBusy[rkey] ? 'true' : undefined}
														aria-describedby={replacing[rkey] && replaceBusy[rkey] ? `busy-${item.id}` : undefined}
														onclick={() => {
															// A running replacement is never cut off (F-3).
															if (replacing[rkey] && replaceBusy[rkey]) return;
															// Bound to the uploader's `busy`, which can't be bound to `undefined`.
															replaceBusy[rkey] ??= false;
															replacing[rkey] = !replacing[rkey];
														}}
													>
														{replacing[rkey] ? 'Close' : 'Replace file'}<span class="sr-only">{' '}of {item.slot_name}</span>
													</button>
													<button type="button" class="link-button danger-link" aria-disabled={waiting} onclick={() => removeItem(v, item)}>
														Remove<span class="sr-only">{' '}{item.slot_name} from {studioTitle(v)}</span>
													</button>
												{/if}
												{#if canManageSlots}
													<SlotNameEditor
														{projectId}
														milestoneId={g.milestone.id}
														slot={{ id: item.slot_id, name: item.slot_name }}
														sharedIn={seenIn(g, item.slot_id)}
														taken={(slots[g.milestone.id] ?? []).filter((o) => o.id !== item.slot_id).map((o) => o.name)}
													/>
												{/if}
												{#if actions.reprocess && (item.file.status === 'ready' || item.file.status === 'failed')}
													{#if isExr(item.file)}
														<!-- QA3-6: the label sits above the menu, so it never wraps letter by letter. -->
														<label class="exr">
															<span>Colour view</span>
															<select class="input" value={exrView[item.id] ?? currentExrView(item.file)} onchange={(e) => (exrView[item.id] = e.currentTarget.value)} data-testid="exr-view">
																{#each EXR_VIEWS as view (view.value)}
																	<option value={view.value}>{view.label}</option>
																{/each}
															</select>
														</label>
													{/if}
													<button type="button" class="link-button" aria-disabled={waiting} onclick={() => reprocess(item)} data-testid="reprocess">
														Re-process<span class="sr-only">{' '}{item.slot_name}</span>
													</button>
												{/if}
											</div>
											<FormMessage message={messages[item.id] ?? ''} />
											{#if actions.edit && replacing[rkey]}
												<Uploader
													project={projectId}
													purpose={v.kind === 'final' ? 'final' : 'review'}
													versionId={v.id}
													slot={{ id: item.slot_id }}
													level={4}
													title={`Replace the file of ${item.slot_name}`}
													bind:busy={replaceBusy[rkey]}
												/>
												{#if replaceBusy[rkey]}
													<p class="hint" id="busy-{item.id}">The new file is still being sent, so this stays open. Cancel the upload to stop it.</p>
												{/if}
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
		outline: 2px solid var(--focus);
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
		color: var(--text-strong);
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
		font-size: 13px;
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
		font-size: 13px;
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
		display: inline-grid;
		gap: 2px;
		color: var(--text-2);
		min-width: 0;
	}
	.exr span {
		white-space: nowrap;
	}
	.exr .input {
		width: auto;
		max-width: 100%;
		min-height: 44px;
	}
	.flags p {
		margin: 0;
	}
	.create {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.slots {
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		padding: var(--space-2) var(--space-3);
	}
	.slots summary {
		cursor: pointer;
		min-height: 44px;
		display: flex;
		align-items: center;
	}
	.slots ul {
		list-style: none;
		margin: var(--space-2) 0 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.slot-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.slot-name {
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.slot-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-4);
		align-items: center;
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
