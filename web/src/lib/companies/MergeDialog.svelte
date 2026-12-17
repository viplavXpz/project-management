<script lang="ts">
	/**
	 * Merge two companies of the same name. The one to keep stays; the other's people, projects and
	 * sign-in people move to it and it is removed. Nothing moves until "Merge" is pressed.
	 */
	import { api, postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { MERGE_MESSAGES, countsLine, mergeBody, mergeTitle, type MergeCounts } from './merge';

	let { open = $bindable(false), keep: keepIn, remove: removeIn, onmerged }: {
		open?: boolean;
		keep: { id: string; name: string };
		remove: { id: string; name: string };
		/** It worked; `keepId` is the company that stays. */
		onmerged?: (keepId: string) => void | Promise<void>;
	} = $props();

	let message = $state('');
	const mutator = createMutator();

	// "Keep the other one instead" swaps the two; it starts as given each time the dialog opens.
	let swapped = $state(false);
	const keep = $derived(swapped ? removeIn : keepIn);
	const remove = $derived(swapped ? keepIn : removeIn);
	let counts = $state<Record<string, MergeCounts>>({});

	async function count(id: string): Promise<MergeCounts> {
		const out: MergeCounts = {};
		try {
			const res = await api(fetch, `/api/companies/${id}/people`);
			if (res.ok) {
				const p = (await res.json()) as { people: unknown[]; also_here: unknown[] };
				out.people = p.people.length + p.also_here.length;
			}
		} catch {
			/* no count */
		}
		try {
			const res = await api(fetch, `/api/companies/${id}/projects`);
			if (res.ok) out.projects = ((await res.json()) as { projects: unknown[] }).projects.length;
		} catch {
			/* no count */
		}
		return out;
	}

	$effect(() => {
		if (!open) return;
		message = '';
		swapped = false;
		counts = {};
		const ids = [keepIn.id, removeIn.id].filter(Boolean);
		for (const id of ids) void count(id).then((c) => (counts = { ...counts, [id]: c }));
	});

	async function merge(event: SubmitEvent) {
		event.preventDefault();
		const result = await mutator.run(() => postJson(fetch, `/api/companies/${keep.id}/merge`, { remove_id: remove.id }), {
			done: `${remove.name} was merged into ${keep.name}`,
			messages: MERGE_MESSAGES,
			onOk: async () => {
				open = false;
				await onmerged?.(keep.id);
			}
		});
		message = messageOf(result);
	}
</script>

<Dialog bind:open title={mergeTitle(remove.name, keep.name)} size="sm" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={merge} novalidate>
		<p class="body" data-testid="merge-body">{mergeBody(remove.name, keep.name)}</p>
		<ul class="counts" data-testid="merge-counts">
			<li><strong>{keep.name}</strong> (kept): {countsLine(counts[keep.id])}</li>
			<li><strong>{remove.name}</strong> (removed): {countsLine(counts[remove.id])}</li>
		</ul>
		<p class="swap"><button type="button" class="btn quiet" onclick={() => (swapped = !swapped)} data-testid="merge-swap">Keep the other one instead</button></p>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn danger" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="merge-confirm">Merge</button>
		</div>
	</form>
</Dialog>

<style>
	.body {
		margin: 0 0 var(--space-3);
		color: var(--text);
	}
	.counts {
		margin: 0 0 var(--space-2);
		padding: 0;
		list-style: none;
		display: grid;
		gap: var(--space-1);
		color: var(--text-2);
	}
	.swap {
		margin: 0 0 var(--space-3);
	}
</style>
