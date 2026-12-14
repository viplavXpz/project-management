<script lang="ts">
	import { invalidate } from '$app/navigation';
	import type { VersionClient, VersionStudio } from '$lib/media/types';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import VersionList from '$lib/project/VersionList.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import type { UnfinishedUpload } from '$lib/upload/client.svelte';
	import {
		clientReviewVersions,
		clientTitle,
		groupByMilestone,
		isSettled,
		mineFirst,
		shortDay,
		listTitle,
		type MilestoneKind
	} from '$lib/project/versions';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import ProjectHeadPanel from '$lib/studio/ProjectHeadPanel.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// One save at a time for the whole page: every part saves through this.
	provideMutator();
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
		return mineFirst(groups, data.me.user_id);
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

	/** "V3, item Hero 16:9" for an unfinished upload this browser remembers. */
	function describeUpload(u: UnfinishedUpload): string | null {
		if (data.side !== 'studio' || !u.versionId) return null;
		const v = (data.versions as VersionStudio[]).find((x) => x.id === u.versionId);
		if (!v) return null;
		const title = v.kind === 'final' ? `final version ${v.number}` : listTitle(v);
		const slotName =
			v.items.find((i) => i.slot_id === u.slotId)?.slot_name ??
			(data.slots[v.milestone_id] ?? []).find((s) => s.id === u.slotId)?.name ??
			null;
		return slotName ? `${title}, item “${slotName}”` : title;
	}

	const archived = $derived(data.side === 'studio' ? data.project.archived : false);
</script>

<svelte:head>
	<title>Versions · {data.project.name} · Xperienz</title>
</svelte:head>

{#key data.id}
	{#if data.side === 'studio'}
		<ProjectHeadPanel id={data.id} head={data.head} section="Versions" previewing={data.previewing} />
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
			company={data.project.client_company_name ?? 'the client'}
			sharing={{
				qcRequired: !!(data.project as { qc_required?: boolean }).qc_required,
				shareBy: (data.project as { share_by?: string }).share_by === 'lead' ? 'lead' : 'artist'
			}}
			readOnly={data.previewing}
			me={data.me.display_name}
			openComments={data.head.openComments ?? {}}
		/>
	{:else}
		<div class="client">
			<PageHeader title={data.head.title} parent={data.head.parent} meta={data.head.meta} />
			<ProjectTabs id={data.id} side="client" />
			<!-- The client has no Versions tab: the page names itself (the milestones are its headings). -->
			<p class="here">Versions</p>
			{#if clientGroups.length === 0}
				<p data-testid="no-versions">The studio hasn’t shared a version with you yet. It appears here when they do.</p>
			{/if}
			{#each clientGroups as g (g.id)}
				<section aria-labelledby="ms-{g.id}">
					<h2 id="ms-{g.id}">{g.name}</h2>
					<List label="Versions of {g.name}" hideLabel count={g.versions.length}>
						{#each g.versions as v (v.id)}
							<ListRow
								testid="client-version"
								name={`${clientTitle(v)}${v.label ? `, ${v.label}` : ''}`}
								href="/projects/{data.id}/versions/{v.id}"
								detail={v.items.map((i) => i.slot_name).join(', ')}
								date={v.shared_at ? shortDay(v.shared_at) : ''}
							/>
						{/each}
					</List>
				</section>
			{/each}
		</div>
	{/if}
{/key}

<style>
	.banner {
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
	}
	.client {
		max-width: 720px;
		margin: 0 auto;
	}
	section {
		margin-bottom: var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-2);
	}
	.here {
		margin: 0 0 var(--space-5);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
