<script lang="ts">
	let { data } = $props();
</script>

<svelte:head>
	<title>{data.project.name} · Xperienz</title>
</svelte:head>

<p><a href="/">← All projects</a></p>
<h1>{data.project.name}</h1>
{#if data.project.code}
	<p class="muted">{data.project.code} · {data.project.client_company_name}</p>
{/if}
<p class="muted">The project workspace arrives in a later release.</p>
