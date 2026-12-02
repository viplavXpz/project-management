<script lang="ts">
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { KIND_LABEL } from '$lib/format';
	import type { VersionClient, VersionStudio } from '$lib/media/types';
	import VersionList from '$lib/project/VersionList.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import type { UnfinishedUpload } from '$lib/upload/client.svelte';
	import {
		clientFullTitle,
		clientReviewVersions,
		clientTitle,
		groupByMilestone,
		isSettled,
		latestShared,
		plural,
		shortDay,
		studioTitle,
		type MilestoneKind
	} from '$lib/project/versions';
	import FormMessage from '$lib/ui/FormMessage.svelte';
import PageHeader from '$lib/ui/PageHeader.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// One save at a time for the whole page: every part saves through this.
	const mutator = provideMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const caps = $derived(new Set(data.can));

	// Studio: while any file is still uploading or processing, look again every 10 seconds.
	const pending = $derived(
		data.side === 'studio' && data.versions.some((v) => v.items.some((i) => !isSettled(i.file.status)))
	);
	$effect(() => {
		if (!pending) return;
		const timer = setInterval(() => void invalidate('app:versions').catch(() => {}), 10_000);
		return () => clearInterval(timer);
	});

	// An artist sees the milestones they work on first (their own, whole or by task); a lead sees plan order.
	const studioGroups = $derived.by(() => {
		if (data.side !== 'studio') return [];
		const groups = groupByMilestone(data.milestones, data.versions as VersionStudio[], (a, b) => b.number - a.number);
		if (caps.has('version.share')) return groups;
		const me = data.me.user_id;
		const mine = (m: (typeof groups)[number]['milestone']) =>
			(m.assignees ?? []).some((p) => p.user_id === me) || (m.tasks ?? []).some((t) => t.assignee?.user_id === me);
		return [...groups.filter((g) => mine(g.milestone)), ...groups.filter((g) => !mine(g.milestone))];
	});
	// Clients: review versions only. Released finals are on Final delivery ("Final 1"), never
	// listed here as a "Version" (QA3-1; the API leaves them out too).
	const clientVersions = $derived(data.side === 'client' ? clientReviewVersions(data.versions as VersionClient[]) : []);
	// Grouped under each version's own milestone name (D9), which the API gives even when the plan
	// was never sent (the client then sees no milestones list): in plan order where the client
	// sees the plan, otherwise by name. Every shared version has a milestone, so no "Other" group.
	const clientGroups = $derived.by(() => {
		if (data.side !== 'client') return [];
		const position = new Map(data.milestones.map((m) => [m.id, m.position]));
		const groups = new Map<string, { id: string; name: string; kind: MilestoneKind; versions: VersionClient[] }>();
		for (const v of clientVersions) {
			const g = groups.get(v.milestone_id);
			if (g) g.versions.push(v);
			else groups.set(v.milestone_id, { id: v.milestone_id, name: v.milestone_name, kind: v.milestone_kind as MilestoneKind, versions: [v] });
		}
		return [...groups.values()]
			.map((g) => ({ ...g, versions: g.versions.sort((a, b) => b.client_number - a.client_number) }))
			.sort(
				(a, b) =>
					(position.get(a.id) ?? Number.MAX_SAFE_INTEGER) - (position.get(b.id) ?? Number.MAX_SAFE_INTEGER) ||
					a.name.localeCompare(b.name)
			);
	});
	const latest = $derived(data.side === 'client' ? latestShared(clientVersions) : null);

	/** "V3, item Hero 16:9" for an unfinished upload this browser remembers. */
	function describeUpload(u: UnfinishedUpload): string | null {
		if (data.side !== 'studio' || !u.versionId) return null;
		const v = (data.versions as VersionStudio[]).find((x) => x.id === u.versionId);
		if (!v) return null;
		const title = v.kind === 'final' ? `final version ${v.number}` : studioTitle(v);
		const slotName =
			v.items.find((i) => i.slot_id === u.slotId)?.slot_name ??
			(data.slots[v.milestone_id] ?? []).find((s) => s.id === u.slotId)?.name ??
			null;
		return slotName ? `${title}, item “${slotName}”` : title;
	}

	let settingsMessage = $state('');
	const archived = $derived(data.side === 'studio' ? data.project.archived : false);

	async function setProjectWatermark(e: Event) {
		settingsMessage = '';
		const box = e.currentTarget as HTMLInputElement;
		const enabled = box.checked;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `/api/projects/${data.id}/watermark`, { enabled }), {
			done: enabled ? 'Watermark on for this project.' : 'Watermark off for this project.',
			trigger: box
		});
		if (result.status !== 'ok') box.checked = !enabled;
		settingsMessage = messageOf(result);
	}

	async function setProxy4k(e: Event) {
		settingsMessage = '';
		const box = e.currentTarget as HTMLInputElement;
		const proxy_4k = box.checked;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `/api/projects/${data.id}/media-settings`, { proxy_4k }), {
			done: proxy_4k ? '4K previews on for files processed from now on.' : '4K previews off for files processed from now on.',
			trigger: box
		});
		if (result.status !== 'ok') box.checked = !proxy_4k;
		settingsMessage = messageOf(result);
	}
</script>

<svelte:head>
	<title>Versions · {data.project.name} · Xperienz</title>
</svelte:head>

{#key data.id}
	{#if data.side === 'studio'}
		<PageHeader title="Versions" parent={{ label: data.project.name, href: `/projects/${data.id}` }} meta={data.project.client_company_name ?? ""} />
		{#if archived}
			<p class="banner" role="status">This project is archived: versions can be viewed and unshared, but not changed or shared.</p>
		{/if}
		{#if data.previewing}
			<p class="muted" data-testid="preview-note">You're previewing, so versions can be viewed but not changed, shared or uploaded to.</p>
		{:else if caps.has('version.upload') || caps.has('final.upload')}
			<!-- P-4: every unfinished upload of this page, once, at the top, with what it is for. -->
			<UnfinishedUploads project={data.id} purposes={['review', 'final']} describe={describeUpload} />
		{/if}

		<VersionList
			projectId={data.id}
			groups={studioGroups}
			versions={data.versions as VersionStudio[]}
			slots={data.slots}
			{caps}
			{archived}
			projectWatermark={data.settings?.watermark_enabled ?? null}
			readOnly={data.previewing}
		/>

		{#if !data.previewing && data.settings && (caps.has('watermark.manage') || caps.has('project.edit'))}
			<details class="settings">
				<summary>Review media settings</summary>
				{#if caps.has('watermark.manage')}
					<label class="switch">
						<input type="checkbox" checked={data.settings.watermark_enabled} onchange={setProjectWatermark} aria-disabled={waiting} data-testid="project-watermark" />
						<span>
							Watermark on review media
							<span class="hint" data-testid="watermark-help">Artists and clients see the same watermark, each with their own name. It shows the viewer’s name, email and the time over every review file, internal ones included. Versions can switch it off one by one.</span>
						</span>
					</label>
				{/if}
				{#if caps.has('project.edit')}
					<label class="switch">
						<input
							type="checkbox"
							checked={data.settings.proxy_4k}
							disabled={archived}
							onchange={setProxy4k}
							aria-disabled={waiting}
							data-testid="project-4k"
						/>
						<span>
							4K previews
							<span class="hint">Also make a 2160p preview of 4K videos, for files processed from now on.</span>
						</span>
					</label>
				{/if}
				<FormMessage message={settingsMessage} />
			</details>
		{/if}

	{:else}
		<p><a class="back" href="/projects/{data.id}">← {data.project.name}</a></p>
		<div class="head">
			<h1>Versions to review</h1>
			<p class="muted">{data.project.name}</p>
		</div>
		{#snippet clientList(versions: VersionClient[])}
			<ul class="client-versions">
				{#each versions as v (v.id)}
					<li data-testid="client-version">
						<a href="/projects/{data.id}/versions/{v.id}">
							<strong>{clientTitle(v)}{v.label ? ` · ${v.label}` : ''}</strong>
						</a>
						<span class="muted">
							{v.shared_at ? `Shared ${shortDay(v.shared_at)} · ` : ''}{plural(v.items.length, 'item')}: {v.items
								.map((i) => i.slot_name)
								.join(', ')}
						</span>
					</li>
				{/each}
			</ul>
		{/snippet}
		{#if clientGroups.length === 0}
			<p class="card" data-testid="no-versions">The studio hasn’t shared a version with you yet. It will appear here when they do.</p>
		{:else}
			{#if latest}
				<p>
					<a class="btn" href="/projects/{data.id}/versions/{latest.id}" data-testid="latest-version">
						Open the latest version ({clientFullTitle(latest, latest.milestone_name)})
					</a>
				</p>
			{/if}
			{#each clientGroups as g (g.id)}
				<section class="card milestone" aria-labelledby="ms-{g.id}">
					<h2 id="ms-{g.id}">{g.name}</h2>
					<p class="muted">{KIND_LABEL[g.kind]}</p>
					{@render clientList(g.versions)}
				</section>
			{/each}
		{/if}
	{/if}
{/key}

<style>
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
	.head {
		margin-bottom: var(--space-4);
	}
	.head h1 {
		margin-bottom: var(--space-1);
	}
	.head p {
		margin: 0;
	}
	.banner {
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
	}
	.settings {
		display: grid;
		gap: var(--space-3);
	}
	.settings summary {
		cursor: pointer;
		min-height: var(--hit);
		display: flex;
		align-items: center;
		font: var(--t-label);
		color: var(--text-2);
	}
	.switch {
		display: flex;
		gap: var(--space-3);
		align-items: flex-start;
		min-height: 44px;
	}
	.switch input {
		margin-top: 3px;
		width: 22px;
		height: 22px;
		flex: none;
	}
	.switch .hint {
		display: block;
	}
	.milestone {
		margin-bottom: var(--space-4);
	}
	.milestone h2 {
		margin-bottom: 0;
	}
	.client-versions {
		list-style: none;
		margin: var(--space-3) 0 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.client-versions li {
		display: grid;
		gap: 2px;
	}
	.client-versions a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
</style>
