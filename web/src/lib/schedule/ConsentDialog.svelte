<script lang="ts">
	/**
	 * The question a change sometimes asks before anything is written (Plan 5 D4): the sent plan
	 * goes back to Draft, or a task stretches its milestone. Confirm sends the change again
	 * with the consent; Cancel leaves everything as it was.
	 *
	 * A change that would pass a client date is a different question (D5): `CrossingDialog`.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { consentSentence } from './change';
	import type { ChangeFlow } from './change.svelte';

	let { flow }: { flow: ChangeFlow } = $props();

	const pending = $derived(flow.pending?.crossing ? null : flow.pending);
	let open = $state(false);
	$effect(() => {
		open = pending !== null;
	});

	const milestoneName = $derived(pending?.bar.milestoneName ?? pending?.bar.name ?? '');
	const sentences = $derived(
		pending?.needs.map((n) => consentSentence(n, { milestoneName, barName: pending.bar.name })) ?? []
	);

	function close() {
		flow.cancel();
		open = false;
	}
</script>

{#if pending}
	<Dialog
		bind:open
		title="Before this changes"
		onOpenChange={(o) => {
			if (!o) flow.cancel();
		}}
	>
		{#each sentences as s (s)}<p>{s}</p>{/each}
		<div class="ui-dialog__actions">
			<button type="button" class="btn secondary" onclick={close}>Cancel</button>
			<button
				type="button"
				class="btn"
				aria-disabled={flow.saving !== null}
				onclick={async () => {
					open = false;
					await flow.confirm();
				}}>Confirm</button
			>
		</div>
	</Dialog>
{/if}
