<script lang="ts">
	/** A list renamed from its row's menu on the Imports page. Another list's name is refused. */
	import { untrack } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { refusal, renameList } from './api';
	import type { ListView } from './types';

	let { list, onclose }: { list: ListView; onclose: () => void } = $props();

	let open = $state(true);
	let name = $state(untrack(() => list.name));
	let message = $state('');
	let attempt = $state(0);
	let busy = $state(false);

	function fail(text: string) {
		message = text;
		attempt++;
	}

	async function save(e?: SubmitEvent) {
		e?.preventDefault();
		if (busy) return;
		const chosen = name.trim().replace(/\s+/g, ' ');
		if (!chosen) return fail('Write a name for the list.');
		if (chosen === list.name) return close();
		busy = true;
		message = '';
		let refused = '';
		try {
			const res = await renameList(fetch, list.id, chosen);
			if (!res.ok) refused = await refusal(res);
		} catch {
			refused = NETWORK_ERROR;
		}
		busy = false;
		if (refused) return fail(refused);
		toast(`Renamed to ${chosen}`);
		open = false;
		onclose();
		await invalidateAll();
	}

	function close() {
		open = false;
		onclose();
	}
</script>

<Dialog bind:open title="Rename {list.name}" size="sm" onOpenChange={(o) => !o && close()}>
	<form class="ui-form body" onsubmit={save}>
		<Field label="List name">
			{#snippet children(a)}
				<input class="input" type="text" maxlength="120" bind:value={name} {...a.input} data-testid="list-rename-name" />
			{/snippet}
		</Field>
		<FormMessage {message} {attempt} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={close}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy ? 'true' : undefined} data-testid="list-rename-save">Rename</button>
		</div>
	</form>
</Dialog>

<style>
	.body {
		display: grid;
		gap: var(--space-3);
	}
</style>
