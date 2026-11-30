<script lang="ts">
	import DeliveryList from '$lib/project/DeliveryList.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// One save at a time for the whole page.
	provideMutator();
</script>

<svelte:head>
	<title>Final delivery · {data.name} · Xperienz</title>
</svelte:head>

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
{#if data.previewing}
	<p class="muted" data-testid="preview-note">You're previewing, so files can be viewed but not uploaded, released or downloaded.</p>
{/if}

{#key data.id}
	{#if data.side === 'studio'}
		<DeliveryList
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
		<DeliveryList side="client" project={data.id} finals={data.finals} readOnly={data.previewing} canDownload={data.canDownload} />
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
