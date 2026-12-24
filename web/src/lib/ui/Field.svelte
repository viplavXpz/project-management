<script lang="ts">
	/**
	 * Field: label, control, and one line under it (the hint, replaced by the error). It wires
	 * `for`, `aria-describedby` and `aria-invalid`, so no page does it by hand.
	 *
	 * ```svelte
	 * <Field label="Project name" error={nameError}>
	 *   {#snippet children(a)}<input class="input" bind:value={name} {...a.input} />{/snippet}
	 * </Field>
	 * <Field label="Role" hint="They can change it later">
	 *   {#snippet children(a)}<Select bind:value={role} options={roles} {...a.kit} />{/snippet}
	 * </Field>
	 * ```
	 *
	 * `a.input` is for a native input, select or textarea; `a.kit` for Select, Combobox, DatePicker
	 * and DateRangePicker (the date pickers still want their own `label`).
	 */
	import type { Snippet } from 'svelte';

	interface Wiring {
		input: { id: string; 'aria-describedby'?: string; 'aria-invalid'?: 'true' };
		kit: { id: string; describedBy?: string; invalid: boolean };
	}

	let { label, hint, error, optional = false, width = 'text', id: ownId, children }: {
		label: string;
		/** Only a consequence the person cannot see. Not how to use the field. */
		hint?: string;
		/** Replaces the hint; what is wrong and what to do. */
		error?: string | null;
		/** Adds "(optional)"; required is the default and is not marked. */
		optional?: boolean;
		/** `text` 360 px (the whole width in a dialog, unless it holds a number), `date` 200 px, `full` the whole column. */
		width?: 'text' | 'date' | 'full';
		/** The control's id, when something else needs to know it. */
		id?: string;
		children: Snippet<[Wiring]>;
	} = $props();

	const uid = $props.id();
	const id = $derived(ownId ?? `${uid}-f`);
	const note = $derived(error || hint ? `${id}-note` : undefined);
	const wiring: Wiring = $derived({
		input: { id, 'aria-describedby': note, 'aria-invalid': error ? 'true' : undefined },
		kit: { id, describedBy: note, invalid: !!error }
	});
</script>

<div class="fld {width}">
	<label for={id}>{label}{#if optional}{' '}<span class="opt">(optional)</span>{/if}</label>
	{@render children(wiring)}
	{#if error}
		<p id={note} class="err" role="alert">{error}</p>
	{:else if hint}
		<p id={note}>{hint}</p>
	{/if}
</div>

<style>
	.fld {
		display: grid;
		/* One column as wide as the field itself: the sentence under a short field may run past it
		   (below), but it never stretches the control. */
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
		max-width: 360px;
		min-width: 0;
	}
	.fld + :global(.fld) {
		margin-top: var(--space-3);
	}
	.date {
		max-width: 200px;
	}
	.full {
		max-width: none;
	}
	/* In a dialog every field but a date (a date picker opens a dialog of its own) or a number takes the dialog's width, so its fields line
	   up as one column (UI audit 23 Dec, no. 74: 360 px fields beside full ones). */
	:global(.ui-dialog) .text:not(:has(:global(input[type='number'], input[type='date'], [aria-haspopup='dialog']))) {
		max-width: none;
	}
	label,
	p {
		font: var(--t-label);
		color: var(--text-2);
		margin: 0;
	}
	p {
		font-weight: 400;
	}
	/* Under a short field (a date, a number) the sentence still gets a line's width, from 768 px.
	   On a phone it wraps under the field: a line's width ran past a sheet's edge there (UI audit
	   24 Dec, no. 36, the Code hint of Edit status). */
	@media (min-width: 768px) {
		.date > p {
			width: max-content;
			max-width: min(360px, calc(100vw - 2 * var(--space-4)));
		}
	}
	.err {
		color: var(--danger);
	}
	.opt {
		font-weight: 400;
	}
	@media (max-width: 767px) {
		.fld {
			max-width: none;
		}
	}
</style>
