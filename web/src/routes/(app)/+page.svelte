<script lang="ts">
	let { data } = $props();
</script>

<svelte:head>
	<title>Projects · Xperienz</title>
</svelte:head>

<h1>Projects</h1>

{#if data.projects.length === 0}
	<p class="muted">You don't have any projects yet.</p>
{:else}
	<ul class="grid">
		{#each data.projects as project (project.id)}
			<li class="card">
				<h2><a href={`/projects/${project.id}`}>{project.name}</a></h2>
				{#if project.code}
					<p class="muted">{project.code} · {project.client_company_name}</p>
				{/if}
			</li>
		{/each}
	</ul>
{/if}

<style>
	.grid {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 18rem), 1fr));
	}
	h2 {
		font-size: 1.1rem;
		margin-bottom: var(--space-2);
	}
	h2 a {
		color: var(--text-strong);
		text-decoration: none;
	}
</style>
