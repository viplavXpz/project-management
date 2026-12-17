<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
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
		untrack(() => ({ draft: data.draft, preview: data.preview }))
	);
	// Another address of this page (`?name=` now, a stored draft later): start from its draft.
	let shown = untrack(() => data.draft);
	$effect(() => {
		const next = data;
		if (next.draft === shown) return;
		shown = next.draft;
		untrack(() => editor.load(next.draft, next.preview));
	});
	onDestroy(() => editor.destroy());
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<PageHeader title="New project" parent={back} />
<DraftForm {editor} companies={data.companies} templates={data.templates} holidays={data.holidays} can={data.can} />
