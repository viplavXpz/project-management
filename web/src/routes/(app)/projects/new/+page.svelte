<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api, postJson, sendJson } from '$lib/api/client';
	import { assistant } from '$lib/assistant/instance';
	import Describe from '$lib/project-draft/Describe.svelte';
	import { Describer } from '$lib/project-draft/describer.svelte';
	import DraftForm from '$lib/project-draft/DraftForm.svelte';
	import { DraftEditor, TYPING_PAUSE_MS } from '$lib/project-draft/editor.svelte';
	import type { DraftRef } from '$lib/project-draft/helper';
	import { ownPlace } from '$lib/shell/items';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	const back = $derived(page.data.me ? ownPlace(page.data.me) : { label: 'Home', href: '/' });

	provideMutator();
	const editor = new DraftEditor(
		(body, signal) => postJson(fetch, '/api/projects/draft/preview', body, { signal }),
		untrack(() => ({ draft: data.draft, preview: data.preview, helper: data.helper })),
		TYPING_PAUSE_MS,
		{
			read: (id) => api(fetch, `/api/projects/draft/${id}`),
			save: (id, body) => sendJson(fetch, 'PUT', `/api/projects/draft/${id}`, body),
			store: (body) => postJson(fetch, '/api/projects/draft/store', body)
		}
	);
	// One project being set up is one draft. What is on the screen is saved before a message goes to
	// the helper, from the box here or the Ask panel, and a change the helper makes to this draft is
	// shown in place: what was typed meanwhile stays. The address holds the draft's id and nothing else.
	let gone = false;
	// What was on the page when the message went: an answer is never put into another project begun since.
	let asked = -1;
	const screen = {
		ready: () => {
			asked = editor.loads;
			return editor.handOver();
		},
		drafted: async (d: DraftRef): Promise<boolean> => {
			if (gone || asked !== editor.loads || !(await editor.refreshFrom(d.id))) return false;
			if (gone) return true;
			if (page.url.searchParams.get('draft') !== d.id) await goto(d.href, { replace: true, reset: false });
			return true;
		}
	};
	onMount(() => assistant.onScreen(screen));
	const describer = new Describer(
		(body) => postJson(fetch, '/api/assistant/chat', body),
		async (d) => {
			// Another project: its own draft, on this page; Back returns to the one before.
			if (!(await screen.drafted(d)) && !gone) await goto(d.href, { reset: false });
		},
		screen.ready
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
		// The draft that is on the screen already: only the address is new.
		const id = page.url.searchParams.get('draft');
		if (id && id === untrack(() => editor.storedId)) return;
		untrack(() => {
			editor.load(next.draft, next.preview, next.helper);
			if (!next.helper) describer.reset();
		});
	});
	onDestroy(() => {
		gone = true;
		editor.destroy();
	});
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<PageHeader title="New project" parent={back} />
{#if data.draftProblem && !editor.helper}<p class="problem" role="status">{data.draftProblem}</p>{/if}
{#if assistant.available}<Describe {describer} drafted={!!editor.helper} />{/if}
<DraftForm {editor} companies={data.companies} templates={data.templates} holidays={data.holidays} can={data.can} />

<style>
	.problem {
		margin: 0 0 var(--space-4);
		color: var(--warning);
		font: var(--t-label);
		font-weight: 400;
	}
</style>
