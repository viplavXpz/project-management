<script lang="ts">
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import UnfinishedUploads from '$lib/upload/UnfinishedUploads.svelte';
	import Uploader from '$lib/upload/Uploader.svelte';

	let { data } = $props();
	provideMutator();
	let uploaded = $state<string[]>([]);
</script>

<svelte:head>
	<title>Upload harness · Xperienz</title>
</svelte:head>

<div class="harness">
	<PageHeader title="Upload harness" />
	<UnfinishedUploads project={data.project} purposes={[data.purpose]} />
	<Uploader
		project={data.project}
		purpose={data.purpose}
		versionId={data.versionId}
		slot={data.slot}
		onuploaded={(fileId) => (uploaded = [...uploaded, fileId])}
	/>
	<ul data-testid="uploaded-files" class="sr-only">
		{#each uploaded as id (id)}<li>{id}</li>{/each}
	</ul>
</div>

<style>
	.harness {
		max-width: 720px;
		margin: 0 auto;
		padding: var(--space-4);
		display: grid;
		gap: var(--space-4);
	}
</style>
