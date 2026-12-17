<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { assistant } from '$lib/assistant/instance';
	import Describe from '$lib/project-draft/Describe.svelte';
	import { Describer } from '$lib/project-draft/describer.svelte';
	import DraftForm from '$lib/project-draft/DraftForm.svelte';
	import { DraftEditor } from '$lib/project-draft/editor.svelte';
	import { ownPlace } from '$lib/shell/items';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	const back = $derived(page.data.me ? ownPlace(page.data.me) : { label: 'Home', href: '/' });

	provideMutator();
	const editor = new DraftEditor(
		(body, signal) => postJson(fetch, '/api/projects/draft/preview', body, { signal }),
		untrack(() => ({ draft: data.draft, preview: data.preview, helper: data.helper }))
	);
	// "Describe the project": each draft the helper makes opens here by its id (the page's load
	// reads it from the server), so the address holds the id and nothing else.
	const describer = new Describer(
		(body) => postJson(fetch, '/api/assistant/chat', body),
		(d) => goto(d.href, { replace: true, reset: false })
	);
	// Another address of this page (`?name=`, or `?draft=<id>` from the helper): start from its
	// draft. Only another address: the page's data reads again for other reasons too (a live
	// update, a save elsewhere), and what the person typed must never go then.
	const addressOf = (u: { searchParams: { get(k: string): string | null } }) => `${u.searchParams.get('draft') ?? ''}|${u.searchParams.get('name') ?? ''}`;
	let shown = untrack(() => addressOf(page.url));
	$effect(() => {
		const next = data;
		const address = addressOf(page.url);
		if (address === shown) return;
		shown = address;
		untrack(() => editor.load(next.draft, next.preview, next.helper));
	});
	onDestroy(() => editor.destroy());
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<PageHeader title="New project" parent={back} />
{#if data.draftProblem}<p class="problem" role="status">{data.draftProblem}</p>{/if}
{#if assistant.available}<Describe {describer} />{/if}
<DraftForm {editor} companies={data.companies} templates={data.templates} holidays={data.holidays} can={data.can} />

<style>
	.problem {
		margin: 0 0 var(--space-4);
		color: var(--warning);
		font: var(--t-label);
		font-weight: 400;
	}
</style>
