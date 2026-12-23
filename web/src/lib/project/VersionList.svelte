<!--
	The studio's versions, one section per milestone and one row per version. A row says what it
	is ("Draft 2" until it is shared, then the client's "Version 1"), where it stands, how many
	items and who made it; its name opens the review and "..." leads to its files and sharing in a
	side panel. Add files on a milestone uploads into its draft (AddFiles), which is made with the
	first file. An artist sees the milestones they work on first and a Lead Artist sees them in plan
	order. Versions that were never shared can be filled and deleted; shared ones are frozen.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import type { ItemStudio, SlotView, VersionStudio } from '$lib/media/types';
	import type { StudioMilestone } from '$lib/project/types';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import { uploadActivity } from '$lib/upload/activity.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import Menu from '$lib/ui/Menu.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { usePanel } from '$lib/ui/panel.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import VersionDetails from './VersionDetails.svelte';
	import {
		listTitle,
		shortDay,
		versionActions,
		versionStanding,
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
		company,
		sharing = null,
		me = '',
		readOnly = false,
		openComments = {}
	}: {
		projectId: string;
		groups: { milestone: StudioMilestone; versions: VersionStudio[] }[];
		/** Every version on the page (for carrying items over). */
		versions: VersionStudio[];
		slots: Record<string, SlotView[]>;
		caps: ReadonlySet<string>;
		archived: boolean;
		projectWatermark: boolean | null;
		company: string;
		sharing?: { qcRequired: boolean; shareBy: 'artist' | 'lead' } | null;
		/** The caller's name. */
		me?: string;
		/** A preview-as session: viewing only (P-15). */
		readOnly?: boolean;
		/** Open comments by milestone id: the Overview knows them, and this page's question is "has it comments?". */
		openComments?: Record<string, number>;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const panel = usePanel();
	let messages = $state<Record<string, string>>({});
	const adders: Record<string, AddFiles | undefined> = $state({});

	const canCreate = $derived(caps.has('version.upload') && !archived && !readOnly);
	/** Renaming and removing a milestone's items (`version.upload`, like the API). */
	const canManageSlots = $derived(caps.has('version.upload') && !archived && !readOnly);

	const openVersion = $derived(versions.find((v) => v.id === panel.id) ?? null);
	/** "No versions yet" once for the page when no milestone has one; else a quiet line per milestone. */
	const openGroup = $derived(openVersion ? groups.find((g) => g.milestone.id === openVersion.milestone_id) : undefined);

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

	function holders(g: { versions: VersionStudio[] }): Map<string, VersionStudio[]> {
		const out = new Map<string, VersionStudio[]>();
		for (const v of g.versions) for (const i of v.items) out.set(i.slot_id, [...(out.get(i.slot_id) ?? []), v]);
		return out;
	}

	function standing(v: VersionStudio): { kind: StatusKind; text: string } {
		const arriving = uploadActivity.get(v.id);
		if (arriving) return { kind: 'in_progress', text: `Uploading, ${arriving.percent}%` };
		const newer = versions.some((o) => o.milestone_id === v.milestone_id && o.visibility === 'shared' && (o.client_number ?? 0) > (v.client_number ?? 0));
		// The client has a newer one: this one is only looked back at.
		if (v.kind === 'review' && v.visibility === 'shared' && newer) return { kind: 'done', text: 'Earlier version' };
		return versionStanding(v);
	}

	/** The version the client has now in this milestone (the newest shared one): where the open comments belong. */
	function clientsVersion(g: { versions: VersionStudio[] }): VersionStudio | undefined {
		return g.versions.filter((v) => v.visibility === 'shared' && v.kind === 'review').sort((a, b) => (b.client_number ?? 0) - (a.client_number ?? 0))[0];
	}

	function detail(v: VersionStudio, g: { milestone: StudioMilestone; versions: VersionStudio[] }): string {
		const n = v.items.length;
		const files = n === 0 ? 'No files yet' : `${n} ${n === 1 ? 'file' : 'files'}`;
		const open = clientsVersion(g)?.id === v.id ? (openComments[g.milestone.id] ?? 0) : 0;
		return `${files}, by ${v.created_by}${open > 0 ? `, ${open} open ${open === 1 ? 'comment' : 'comments'}` : ''}`;
	}

	// What the client has, and what has comments, comes first; milestones with nothing are one line at the end.
	const full = $derived(groups.filter((g) => g.versions.length > 0));
	const empty = $derived(groups.filter((g) => g.versions.length === 0 && g.milestone.kind !== 'delivery'));
	const delivery = $derived(groups.filter((g) => g.versions.length === 0 && g.milestone.kind === 'delivery'));

	function replaceItem(g: { milestone: StudioMilestone }, item: ItemStudio) {
		adders[g.milestone.id]?.choose({ id: item.slot_id, name: item.slot_name });
	}
</script>


{#snippet section(g: { milestone: StudioMilestone; versions: VersionStudio[] })}
	{@const m = g.milestone}
	{@const mKind = m.kind as MilestoneKind}
	{@const msSlots = slots[m.id] ?? []}
	<section class="milestone" aria-labelledby="ms-{m.id}" data-testid="milestone-versions">
		<div class="ms-head">
			<div class="ms-title">
				<h2 id="ms-{m.id}">{m.name}</h2>
				{#if mKind === 'internal'}<p class="meta"><Status kind="neutral" text="Internal" /> Never shown to the client</p>{:else if mKind === 'review'}<p class="meta"><Status kind="neutral" text="Client review milestone" /> Versions you share go to the client for review</p>{/if}
			</div>
			{#if canCreate && mKind !== 'delivery'}
				<!-- Also while a share waits: new files then start the next draft (pickDraft). -->
				<AddFiles
					bind:this={adders[m.id]}
					project={projectId}
					milestoneId={m.id}
					milestoneName={m.name}
					label="Add a version"
				/>
			{/if}
		</div>
		{#if mKind === 'delivery'}
			<!-- P-15: always point to where finals are made, not only once one exists. -->
			<p class="meta">The final files are added, checked and delivered under Files.</p>
			<p><a class="btn quiet small" href="/projects/{projectId}/files#finals" data-testid="delivery-link">Go to Files</a></p>
		{/if}

		{#if g.versions.length > 0}
		<List label={`Versions of ${m.name}`} hideLabel count={g.versions.length}>
			{#each g.versions as v (v.id)}
				{@const st = standing(v)}
				<ListRow
					name={listTitle(v)}
					href={v.items.length > 0 ? `/projects/${projectId}/versions/${v.id}` : undefined}
					onopen={v.items.length > 0 ? undefined : () => panel.open(v.id)}
					selected={panel.id === v.id}
					detail={detail(v, g)}
					action={v.items.length > 0 ? { label: 'Open the review', name: `Open the review of ${listTitle(v)}`, href: `/projects/${projectId}/versions/${v.id}` } : null}
					date={shortDay(v.shared_at ?? v.created_at)}
					testid="version-row"
					guide={v.visibility === 'shared' ? undefined : 'draft-row'}
					menu={[
						{ label: 'Files and sharing', onselect: () => panel.open(v.id) }
					]}
				>
					{#snippet status()}<Status kind={st.kind} text={st.text} />{/snippet}
				</ListRow>
			{/each}
		</List>
		{/if}

		{#if canManageSlots && msSlots.length > 0}
			{@const held = holders(g)}
			<details class="slots" data-testid="milestone-items">
				<summary>Files of {m.name} ({msSlots.length})</summary>
				<ul>
					{#each msSlots as s (s.id)}
						{@const users = held.get(s.id) ?? []}
						<li class="slot-row" data-testid="milestone-item">
							<span class="slot-name">{s.name}</span>
							<span class="meta">{users.length === 0 ? 'In no version' : `In ${users.map((v) => listTitle(v)).join(', ')}`}</span>
							{#if users.length === 0}
								<button type="button" class="btn quiet small danger-link" aria-disabled={waiting} onclick={() => removeSlot(m, s)}>
									Remove<span class="sr-only">{' '}the item {s.name}</span>
								</button>
							{/if}
							<FormMessage message={messages[`slot-${s.id}`] ?? ''} />
						</li>
					{/each}
				</ul>
			</details>
		{/if}
	</section>
{/snippet}

{#each full as g (g.milestone.id)}{@render section(g)}{/each}

{#if empty.length > 0}
	<section class="milestone empties" aria-labelledby="no-versions-h" data-testid="no-versions">
		<div class="ms-head">
			<h2 id="no-versions-h">No versions yet</h2>
			{#if canCreate && !page.data.me?.preview_of}
				<!-- One button for all of them; each milestone keeps its own (hidden) chooser, so an upload survives. -->
				{#if empty.length === 1}
					<button type="button" class="btn quiet small" data-testid="add-version-to" data-guide="add-files" onclick={() => adders[empty[0].milestone.id]?.choose(null)}>Add a version to {empty[0].milestone.name}</button>
				{:else}
					<Menu
						label="Add a version to"
						items={empty.map((g) => ({ label: g.milestone.name, onselect: () => adders[g.milestone.id]?.choose(null) }))}
					>
						{#snippet trigger({ props })}
							<button {...props} type="button" class="btn quiet small" data-testid="add-version-to" data-guide="add-files">Add a version to…</button>
						{/snippet}
					</Menu>
				{/if}
			{/if}
		</div>
		<ul>
			{#each empty as g (g.milestone.id)}
				{@const m = g.milestone}
				<li data-testid="milestone-versions">
					<span class="empty-name">{m.name}{#if m.kind === 'internal'}<span class="meta">{' (internal)'}</span>{/if}</span>
					{#if canCreate}
						<AddFiles bind:this={adders[m.id]} project={projectId} milestoneId={m.id} milestoneName={m.name} label="Add a version" bare />
					{/if}
				</li>
			{/each}
		</ul>
	</section>
{/if}

{#each delivery as g (g.milestone.id)}{@render section(g)}{/each}

<SidePanel key={openVersion && openGroup ? panel.id : null} title={openVersion ? listTitle(openVersion) : ''} onclose={panel.close}>
	{#if openVersion && openGroup}
		{@const actions = versionActions(openVersion, { caps, milestoneKind: openGroup.milestone.kind as MilestoneKind, archived, readOnly })}
		<article data-testid="version-detail" data-version={openVersion.number}>
			<VersionDetails
				{projectId}
				version={openVersion}
				milestone={openGroup.milestone}
				siblings={openGroup.versions}
				allVersions={versions}
				slots={slots[openVersion.milestone_id] ?? []}
				{actions}
				{canManageSlots}
				{projectWatermark}
				{company}
				{sharing}
				{me}
				holdsShare={caps.has('version.share') && !readOnly}
				onreplace={(item) => replaceItem(openGroup, item)}
			/>
		</article>
	{/if}
</SidePanel>

<style>
	.milestone {
		display: grid;
		gap: var(--space-3);
		margin-bottom: var(--space-7);
	}
	/* The section owns the gaps. */
	.milestone > :global(.group) {
		margin: 0;
	}
	.ms-head {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.ms-title {
		min-width: 0;
		flex: 1 1 14rem;
	}
	.ms-title h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	.empties ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.empties li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		min-height: var(--hit);
		border-bottom: 1px solid var(--border);
	}
	.empties h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	.empty-name {
		color: var(--text);
	}
	.meta {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.slots summary {
		cursor: pointer;
		min-height: var(--hit);
		display: flex;
		align-items: center;
		font: var(--t-label);
		color: var(--text-2);
	}
	.slots ul {
		list-style: none;
		margin: 0;
		padding: 0;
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
		color: var(--text-strong);
	}
	.danger-link {
		color: var(--danger);
	}
</style>
