<script lang="ts">
	/**
	 * Move to… (design §9.2): the sales lead gives people or companies to a rep, or back to the
	 * unassigned pool, by hand (`POST /api/sales/assign`). A person at a company moves with the
	 * whole company, and the dialog says so. Nothing moves until "Move" is pressed.
	 */
	import { api, postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { POOL, assignBody, moveOptions, movedText } from './assign';
	import { PEOPLE_MESSAGES } from './messages';

	let { open = $bindable(false), title, personIds = [], companyIds = [], onmoved }: {
		open?: boolean;
		/** "Move 2 people", "Move Brightleaf". */
		title: string;
		personIds?: string[];
		companyIds?: string[];
		onmoved?: () => void | Promise<void>;
	} = $props();

	let reps = $state<{ user_id: string; name: string }[]>([]);
	let to = $state('');
	let message = $state('');
	const mutator = createMutator();

	$effect(() => {
		if (!open) return;
		to = '';
		message = '';
		void (async () => {
			try {
				const res = await api(fetch, '/api/sales/reps');
				if (res.ok) reps = ((await res.json()) as { reps: { user_id: string; name: string }[] }).reps;
			} catch {
				message = 'The reps could not be loaded. Try again.';
			}
		})();
	});

	async function move(event: SubmitEvent) {
		event.preventDefault();
		if (!to) {
			message = 'Choose who gets them.';
			return;
		}
		const name = to === POOL ? null : (reps.find((r) => r.user_id === to)?.name ?? 'the rep');
		const r = await mutator.run<{ people: number; companies: number }>(
			() => postJson(fetch, '/api/sales/assign', assignBody({ personIds, companyIds }, to)),
			{
				done: () => movedText({ people: personIds.length, companies: companyIds.length }, name),
				messages: PEOPLE_MESSAGES,
				onOk: async () => {
					open = false;
					await onmoved?.();
				}
			}
		);
		message = messageOf(r);
	}
</script>

<Dialog bind:open {title} description="Colleagues at the same company move with them." dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={move} novalidate>
		<Field label="Move to">
			{#snippet children(a)}<Select bind:value={to} options={moveOptions(reps)} placeholder="Choose a rep" testid="move-to" {...a.kit} />{/snippet}
		</Field>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="move-save">Move</button>
		</div>
	</form>
</Dialog>
