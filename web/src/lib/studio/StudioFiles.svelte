<!-- Every file of the project for the studio: the final files with their delivery, then the brief. -->
<script lang="ts">
	import BriefFiles from '$lib/files/BriefFiles.svelte';
	import type { BriefFileStudio, DownloadLogEntry, FinalVersionStudio } from '$lib/media/types';
	import DeliveryList from '$lib/project/DeliveryList.svelte';
	import type { UnfinishedUpload } from '$lib/upload/client.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data }: {
		data: {
			id: string;
			name: string;
			archived: boolean;
			previewing: boolean;
			deliveryMilestone: { id: string; name: string } | null;
			slotNames: string[];
			finals: FinalVersionStudio[];
			downloads: DownloadLogEntry[];
			brief: BriefFileStudio[];
			can: {
				upload: boolean;
				release: boolean;
				record: boolean;
				people: boolean;
				manageSlots: boolean;
				downloadAny: boolean;
				downloadReleased: boolean;
				uploadBrief: boolean;
				editAnyNote: boolean;
			};
		};
	} = $props();

	/** "Final 2, Hero film" for an unfinished upload this browser remembers. */
	function describeUpload(u: UnfinishedUpload): string | null {
		const v = u.versionId ? data.finals.find((x) => x.id === u.versionId) : undefined;
		if (!v) return null;
		const slot = v.items.find((i) => i.slot_id === u.slotId)?.slot_name;
		return slot ? `Final ${v.number}, ${slot}` : `Final ${v.number}`;
	}
</script>

<div class="page">
	<PageHeader title="Files" parent={{ label: data.name, href: `/projects/${data.id}` }} />
	<ProjectTabs id={data.id} side="studio" />
	{#if data.previewing}
		<p data-testid="preview-note">You're previewing, so files can be viewed but not uploaded, delivered, downloaded or removed.</p>
	{/if}
	<section id="finals" aria-labelledby="finals-h" data-guide="final-files">
		<h2 id="finals-h" tabindex="-1">Final files</h2>
		{#if !data.previewing && data.can.upload && !data.archived}
			<UnfinishedUploads project={data.id} purposes={['final']} describe={describeUpload} />
		{/if}
		<DeliveryList
			slotNames={data.slotNames}
			project={data.id}
			finals={data.finals}
			downloads={data.downloads}
			deliveryMilestone={data.deliveryMilestone}
			archived={data.archived}
			readOnly={data.previewing}
			can={data.can}
		/>
	</section>
	<BriefFiles id={data.id} files={data.brief} studio canUpload={data.can.uploadBrief} editAnyNote={data.can.editAnyNote} archived={data.archived} readOnly={data.previewing} />
</div>

<style>
	/* The same width as the project's other tabs (no jump between them); text keeps a reading width. */
	.page :global(p) {
		max-width: var(--read);
	}
	section {
		margin: 0 0 var(--space-7);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	h2 {
		margin: 0 0 var(--space-4);
		padding-bottom: var(--space-2);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
