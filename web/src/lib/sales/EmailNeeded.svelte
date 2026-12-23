<script lang="ts">
	/**
	 * "Client's email, needed for Mail brochure" (owner's decisions, 23 Dec; `emailLabel`):
	 * the box a form shows when the status chosen needs the client's email and the lead has none
	 * (or it bounced). The form decides when to draw it and what to send with `emailStep`
	 * (`email-rule.ts`); this is only the labelled field. Used by the outcome form; booking a
	 * meeting draws the same box.
	 */
	import { BOUNCED_TEXT, EMAIL_LABEL } from './email-rule';

	let {
		value = $bindable(''),
		bounced = false,
		label = EMAIL_LABEL,
		id = 'email-needed',
		testid = 'email-needed',
		describedby,
		invalid = false
	}: {
		/** What is typed (send `cleanEmail(value)`). */
		value?: string;
		/** The email on file bounced: says so under the box. */
		bounced?: boolean;
		label?: string;
		/** The input's id (one per form on the page). */
		id?: string;
		testid?: string;
		/** The id of the form's own "why" line, read with the field. */
		describedby?: string;
		/** Save was pressed with no valid email yet: the box is marked. */
		invalid?: boolean;
	} = $props();

	const hint = $derived(bounced ? `${id}-hint` : undefined);
	const described = $derived([hint, describedby].filter(Boolean).join(' ') || undefined);
</script>

<div class="email-needed" data-testid={testid}>
	<label for={id}>{label}</label>
	<input
		{id}
		class="input"
		type="email"
		inputmode="email"
		autocomplete="off"
		spellcheck="false"
		placeholder="name@company.com"
		maxlength="254"
		aria-describedby={described}
		aria-invalid={invalid ? 'true' : undefined}
		bind:value
		data-testid="{testid}-input"
	/>
	{#if bounced}<p class="hint" id={hint}>{BOUNCED_TEXT}</p>{/if}
</div>

<style>
	.email-needed {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
	}
	label {
		font: var(--t-label);
		color: var(--text-strong);
	}
	input {
		width: 100%;
		min-width: 0;
	}
	.hint {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
