<script lang="ts">
	import { tick } from 'svelte';
	import { confirmState } from './confirm.svelte';

	let dialog: HTMLDialogElement | undefined = $state();
	let cancelButton: HTMLButtonElement | undefined = $state();
	let returnFocus: HTMLElement | null = null;

	$effect(() => {
		const current = confirmState.current;
		if (!dialog) return;
		if (current && !dialog.open) {
			returnFocus = document.activeElement as HTMLElement | null;
			dialog.showModal();
			tick().then(() => cancelButton?.focus());
		} else if (!current && dialog.open) {
			dialog.close();
		}
	});

	function finish(ok: boolean) {
		const current = confirmState.current;
		confirmState.current = null;
		current?.resolve(ok);
		dialog?.close();
		returnFocus?.focus();
	}
</script>

<dialog
	bind:this={dialog}
	class="confirm"
	aria-labelledby="confirm-title"
	aria-describedby={confirmState.current?.body ? 'confirm-body' : undefined}
	oncancel={(e) => {
		e.preventDefault();
		finish(false);
	}}
>
	{#if confirmState.current}
		<h2 id="confirm-title">{confirmState.current.title}</h2>
		{#if confirmState.current.body}
			<p id="confirm-body" class="muted">{confirmState.current.body}</p>
		{/if}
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
		<div class="buttons">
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
</dialog>

<style>
	.confirm {
		width: min(28rem, calc(100vw - 2 * var(--space-4)));
		background: var(--surface-1);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-5);
		overflow-wrap: anywhere;
	}
	.confirm::backdrop {
		background: rgb(0 0 0 / 0.6);
	}
	h2 {
		font-size: 1.15rem;
	}
	.items-label {
		margin-bottom: var(--space-1);
		font-weight: 600;
		color: var(--text-strong);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.danger {
		background: var(--danger);
		color: #111;
	}
	.danger:hover:not(:disabled) {
		background: #ff7a7e;
		color: #111;
	}
</style>
