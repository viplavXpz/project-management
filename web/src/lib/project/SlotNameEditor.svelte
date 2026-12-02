<!--
	Rename one item (slot) of a milestone: a Rename button that opens a one-line form (P-1,
	QA3-15). The name is what the client sees, on every version that holds the item; when one of
	those was already shown to the client, the form says so before saving.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { itemNameProblem, MAX_ITEM_NAME } from '$lib/upload/plan';

	let {
		projectId,
		milestoneId,
		slot,
		sharedIn = [],
		taken = []
	}: {
		projectId: string;
		milestoneId: string;
		slot: { id: string; name: string };
		/** Titles of versions holding this item that the client has seen ("V1", "Final version 1"). */
		sharedIn?: string[];
		/** The milestone's other item names (a clash is refused by the API too). */
		taken?: string[];
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const uid = $derived(`rename-${slot.id}`);
	let open = $state(false);
	let draft = $state('');
	let problem = $state('');
	let field: HTMLInputElement | undefined = $state();
	let opener: HTMLButtonElement | undefined = $state();

	async function start() {
		draft = slot.name;
		problem = '';
		open = true;
		await tick();
		field?.focus();
		field?.select();
	}

	async function close() {
		open = false;
		problem = '';
		await tick();
		opener?.focus();
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const name = draft.trim();
		problem = itemNameProblem(name, false) ?? '';
		if (!problem && name.toLowerCase() !== slot.name.toLowerCase() && taken.some((t) => t.toLowerCase() === name.toLowerCase())) {
			problem = 'This milestone already has an item with that name.';
		}
		if (problem) {
			field?.focus();
			return;
		}
		if (name === slot.name) return close();
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'PATCH',
					`/api/projects/${encodeURIComponent(projectId)}/milestones/${encodeURIComponent(milestoneId)}/slots/${encodeURIComponent(slot.id)}`,
					{ name }
				),
			{
				done: `Renamed to ${name}.`,
				onSettled: (r) => {
					if (r.status === 'ok') open = false;
				},
				fallback: () => opener
			}
		);
		problem = messageOf(result);
	}
</script>

{#if open}
	<form class="rename" onsubmit={save} novalidate data-testid="rename-item">
		<label for="{uid}-name">New name for {slot.name}</label>
		<input
			id="{uid}-name"
			class="input"
			type="text"
			maxlength={MAX_ITEM_NAME + 1}
			autocomplete="off"
			bind:this={field}
			bind:value={draft}
			aria-invalid={problem ? 'true' : undefined}
			aria-describedby="{uid}-hint{problem ? ` ${uid}-error` : ''}"
		/>
		<p class="hint" id="{uid}-hint">
			The client sees this name, never the file’s name.
			{#if sharedIn.length > 0}
				It changes on {sharedIn.join(', ')} too, which the client has already seen.
			{/if}
		</p>
		<FormMessage message={problem} id="{uid}-error" />
		<div class="actions">
			<button type="submit" class="btn small" aria-disabled={waiting}>Save name</button>
			<button type="button" class="btn secondary small" onclick={close}>Cancel</button>
		</div>
	</form>
{:else}
	<button type="button" class="link-button" bind:this={opener} onclick={start} data-testid="rename-item-button">
		Rename<span class="sr-only">{' '}{slot.name}</span>
	</button>
{/if}

<style>
	.rename {
		display: grid;
		gap: var(--space-2);
		flex-basis: 100%;
		max-width: 32rem;
	}
	.rename .hint {
		margin: 0;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
