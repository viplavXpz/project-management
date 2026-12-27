<script lang="ts">
	import { page } from '$app/state';
	import { canReadCorrectionHelp, CORRECTION_HELP } from '$lib/help/links';
	import ClientHelp from '$lib/client/ClientHelp.svelte';
	import GuideList from '$lib/guides/GuideList.svelte';
	import { guides } from '$lib/guides/run.svelte';
	import { offered } from '$lib/guides/visible';
	import { SALES_GUIDES } from '$lib/guides/catalogue';
	import { usesSales } from '$lib/nav';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	const studio = $derived(data.me?.side === 'studio');
	// What this person is offered (UI audit 23 Dec, no. 54): a walk-through on a project only with a
	// project, the sharing guide only for someone with a right on the studio's work.
	const walks = $derived(studio ? offered(guides.list(), data.me, data.projects.length).length : 0);
	const studioWork = $derived((data.me?.studio_caps?.length ?? 0) > 0 || data.projects.length > 0);
	// The sales guides (UI round 2, no. 14: Help was a dead end for a rep): a call, its outcome, a
	// meeting.
	const sales = $derived(!!data.me && usesSales(data.me));
	const articles = $derived([
		...(sales ? SALES_GUIDES : []),
		...(canReadCorrectionHelp(data.me?.studio_caps) ? [{ title: 'Correcting a recorded decision', href: CORRECTION_HELP }] : []),
		...(studio && studioWork ? [{ title: 'Sharing, and checking work before it goes to the client', href: '/help/sharing-and-qc' }] : [])
	]);
</script>

<svelte:head><title>Help · Xperienz</title></svelte:head>

{#if data.me?.side === 'client'}
	<ClientHelp projects={data.studioContacts ?? []} />
{:else}
<div class="help" data-testid="help">
	<PageHeader title="Help" />

	<!-- The walk-throughs lead: they are what people come for. The articles follow. -->
	<!-- Walk-throughs are for the studio's people only; a client sees the articles alone. -->
	{#if studio && walks > 0}
		<section aria-labelledby="help-guides">
			<h2 id="help-guides">Walk-throughs</h2>
			<p class="muted">Each one shows you the real buttons on your own screen, step by step.</p>
			<GuideList me={data.me} projects={data.projects} chosen={page.url.searchParams.get('project')} />
		</section>
	{/if}

	{#if articles.length > 0}
		<section aria-labelledby="help-articles">
			<h2 id="help-articles">{walks > 0 ? 'More guides' : 'Guides'}</h2>
			<ul role="list" class="articles">
				{#each articles as a (a.href)}<li><a class="tap" href={a.href}>{a.title}</a></li>{/each}
			</ul>
		</section>
	{/if}
	{#if walks === 0 && articles.length === 0}
		<EmptyState line="There is no guide for your work here yet. Ask your manager or the Admin." testid="help-empty" />
	{/if}
</div>
{/if}

<style>
	.help {
		display: grid;
		max-width: var(--read);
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
