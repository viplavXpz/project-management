<script lang="ts">
	import { page } from '$app/state';
	import { canReadCorrectionHelp, CORRECTION_HELP } from '$lib/help/links';
	import GuideList from '$lib/guides/GuideList.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	const studio = $derived(data.me?.side === 'studio');
	const articles = $derived([
		...(canReadCorrectionHelp(data.me?.studio_caps) ? [{ title: 'Correcting a recorded decision', href: CORRECTION_HELP }] : []),
		...(studio ? [{ title: 'Sharing and QC', href: '/help/sharing-and-qc' }] : [])
	]);
</script>

<svelte:head><title>Help · Xperienz</title></svelte:head>

<div class="help" data-testid="help">
	<PageHeader title="Help" />

	{#if articles.length > 0}
		<section aria-labelledby="help-articles">
			<h2 id="help-articles">Articles</h2>
			<ul role="list" class="articles">
				{#each articles as a (a.href)}<li><a class="tap" href={a.href}>{a.title}</a></li>{/each}
			</ul>
		</section>
	{/if}

	<!-- Walk-throughs are for the studio's people only; a client sees the articles alone. -->
	{#if studio}
		<section aria-labelledby="help-guides">
			<h2 id="help-guides">Walk-throughs</h2>
			<p class="muted">Each one shows you the real buttons on your own screen, step by step.</p>
			<GuideList me={data.me} projects={data.projects} chosen={page.url.searchParams.get('project')} />
		</section>
	{:else if articles.length === 0}
		<p class="muted">There's nothing here for you yet.</p>
	{/if}
</div>

<style>
	.help {
		display: grid;
		gap: var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.articles {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: var(--space-2);
	}
</style>
