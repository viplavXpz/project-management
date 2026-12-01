<script lang="ts">
	import ExportButtons from '$lib/export/ExportButtons.svelte';
	import History from '$lib/project/History.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>Decision history · {data.project.name} · Xperienz</title>
</svelte:head>

<p><a class="back" href="/projects/{data.id}">← {data.project.name}</a></p>

<h1>Decision history</h1>
<p class="muted">
	Everything the client decided in the portal, or the studio recorded for them, oldest at the bottom. Use the export
	when you need a copy for a dispute: it carries a fingerprint the audit log keeps.
</p>

{#if data.canExport && !data.previewing}
	<section class="card" aria-label="Export">
		<h2>Export</h2>
		<ExportButtons projectId={data.id} />
	</section>
{/if}

<section class="card" aria-label="History">
	<History entries={data.history} audience="studio" correctionLink={data.canCorrect} />
</section>

<style>
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--accent);
	}
</style>
