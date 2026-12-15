<script lang="ts">
	/**
	 * Merge two companies of the same name. The one to keep stays; the other's people, projects and
	 * sign-in people move to it and it is removed. Nothing moves until "Merge" is pressed.
	 */
	import { postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { MERGE_MESSAGES, mergeBody, mergeTitle } from './merge';

	let { open = $bindable(false), keep, remove, onmerged }: {
		open?: boolean;
		keep: { id: string; name: string };
		remove: { id: string; name: string };
		/** It worked; `keepId` is the company that stays. */
		onmerged?: (keepId: string) => void | Promise<void>;
	} = $props();

	let message = $state('');
	const mutator = createMutator();

	$effect(() => {
		if (open) message = '';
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
</style>
