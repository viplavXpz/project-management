<script lang="ts">
	import Dialog from './Dialog.svelte';
	import { confirmState } from './confirm.svelte';

	let cancelButton: HTMLButtonElement | undefined = $state();

	function finish(ok: boolean) {
		const current = confirmState.current;
		confirmState.current = null;
		current?.resolve(ok);
	}
</script>

<Dialog
	open={confirmState.current !== null}
	onOpenChange={(open) => {
		if (!open) finish(false);
	}}
	size="sm"
	class="confirm"
	title={confirmState.current?.title ?? ''}
	description={confirmState.current?.body}
	initialFocus={() => cancelButton}
>
	{#if confirmState.current}
		{#if confirmState.current.items?.length}
			{#if confirmState.current.itemsLabel}
				<p class="items-label" id="confirm-items-label">{confirmState.current.itemsLabel}</p>
			{/if}
			<ul class="items" aria-labelledby={confirmState.current.itemsLabel ? 'confirm-items-label' : undefined}>
				{#each confirmState.current.items as item, i (i)}
					<li>{item}</li>
				{/each}
			</ul>
		{/if}
		{#if confirmState.current.after}
			<p class="muted">{confirmState.current.after}</p>
		{/if}
		<div class="ui-dialog__actions">
			<button type="button" class="btn secondary" bind:this={cancelButton} onclick={() => finish(false)}>
				{confirmState.current.cancelLabel ?? 'Cancel'}
			</button>
			<button
				type="button"
				class="btn"
				class:danger={confirmState.current.danger}
				onclick={() => finish(true)}
			>
				{confirmState.current.confirmLabel}
			</button>
		</div>
	{/if}
</Dialog>

<style>
	.items-label {
		margin-bottom: var(--space-1);
		font-weight: 600;
		color: var(--text-strong);
	}
</style>
