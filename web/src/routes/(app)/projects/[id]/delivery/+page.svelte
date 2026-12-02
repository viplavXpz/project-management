<script lang="ts">
	import DeliveryList from '$lib/project/DeliveryList.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import type { UnfinishedUpload } from '$lib/upload/client.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	// One save at a time for the whole page.
	provideMutator();

	/** "final version 2, item “Master 1”" for an unfinished upload this browser remembers. */
	function describeUpload(u: UnfinishedUpload): string | null {
		if (data.side !== 'studio' || !u.versionId) return null;
		const v = data.finals.find((x) => x.id === u.versionId);
		if (!v) return null;
		const slot = v.items.find((i) => i.slot_id === u.slotId)?.slot_name;
		return slot ? `final version ${v.number}, item “${slot}”` : `final version ${v.number}`;
	}
</script>

<svelte:head>
	<title>Final delivery · {data.name} · Xperienz</title>
</svelte:head>

{#if data.side === 'studio'}
	<PageHeader title="Final delivery" parent={{ label: data.name, href: `/projects/${data.id}` }} />
{:else}
	<nav class="crumbs" aria-label="Breadcrumb">
		<a href="/projects/{data.id}">{data.name}</a>
		<span aria-hidden="true">›</span>
		<span aria-current="page">Final delivery</span>
	</nav>

	<h1>Final delivery</h1>
	<p class="muted intro">
		{#if data.side === 'client'}
			The final master files, in full quality and without a watermark.
		{:else}
			Upload the final masters, check that each one arrived intact, and release them to the client.
		{/if}
	</p>
{/if}
{#if data.previewing}
	<p class="muted" data-testid="preview-note">You're previewing, so files can be viewed but not uploaded, released or downloaded.</p>
{/if}

{#key data.id}
	{#if data.side === 'studio'}
		{#if !data.previewing && data.can.upload && !data.archived}
			<!-- P-4: unfinished master uploads, once, at the top, with what each is for. -->
			<UnfinishedUploads project={data.id} purposes={['final']} describe={describeUpload} />
		{/if}
		<DeliveryList
			slotNames={data.slotNames}
			side="studio"
			project={data.id}
			finals={data.finals}
			downloads={data.downloads}
			deliveryMilestone={data.deliveryMilestone}
			archived={data.archived}
			readOnly={data.previewing}
			can={data.can}
		/>
	{:else}
		<DeliveryList
			side="client"
			project={data.id}
			finals={data.finals}
			withdrawn={data.withdrawn}
			readOnly={data.previewing}
			canDownload={data.canDownload}
		/>
	{/if}
{/key}

<style>
	.crumbs {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		margin-bottom: var(--space-3);
		color: var(--text-2);
	}
	.intro {
		margin: 0 0 var(--space-5);
		max-width: 70ch;
	}
</style>
