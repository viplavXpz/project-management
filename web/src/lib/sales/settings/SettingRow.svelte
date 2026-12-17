<script lang="ts">
	/**
	 * One setting on a Sales settings page: the label and its explanation on the left, the control
	 * on the right (a number box, a time, a switch), so a long label never wraps in a narrow
	 * column beside a small box. On a phone the control goes under the text. It wires `for`,
	 * `aria-describedby` and `aria-invalid` as `Field` does (`a.input` for a native input, `a.kit`
	 * for `Select`).
	 */
	import type { Snippet } from 'svelte';

	interface Wiring {
		input: { id: string; 'aria-describedby'?: string; 'aria-invalid'?: 'true' };
		kit: { id: string; describedBy?: string; invalid: boolean };
	}

	let { label, hint, error, children }: { label: string; hint?: string; error?: string | null; children: Snippet<[Wiring]> } = $props();

	const uid = $props.id();
	const id = $derived(`${uid}-s`);
	const note = $derived(error || hint ? `${id}-note` : undefined);
	const wiring: Wiring = $derived({
		input: { id, 'aria-describedby': note, 'aria-invalid': error ? 'true' : undefined },
		kit: { id, describedBy: note, invalid: !!error }
	});
</script>

<div class="setting">
	<div class="text">
		<label for={id}>{label}</label>
		{#if error}<p id={note} class="err" role="alert">{error}</p>{:else if hint}<p id={note}>{hint}</p>{/if}
	</div>
	<div class="control">{@render children(wiring)}</div>
</div>

<style>
	.setting {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2) var(--space-5);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.text {
		flex: 1 1 auto;
		min-width: 0;
		max-width: 36rem;
		display: grid;
		gap: var(--space-1);
	}
	label {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.err {
		color: var(--danger);
	}
	.control {
		flex: none;
		min-width: 0;
	}
	.control :global(.ui-field) {
		min-width: 12rem;
		max-width: 100%;
	}
	@media (max-width: 767px) {
		.control :global(.ui-field) {
			width: 100%;
		}
		.setting {
			flex-direction: column;
		}
		/* Full width under the text: the column's flex-start would leave it as wide as its content. */
		.control {
			flex: 1 1 auto;
			align-self: stretch;
			max-width: 100%;
		}
	}
</style>
