<script lang="ts">
	/**
	 * The three-state strip of a piece of work: Not started, In progress, Done. A segmented
	 * control, not radios: arrow keys never save, each button is one explicit save. The same strip
	 * is used on a task, a milestone and a client fix (critique S15).
	 */
	let {
		label,
		options,
		value,
		busy = false,
		onselect
	}: {
		/** "Status of Hero film": names the group. */
		label: string;
		options: readonly { value: string; label: string }[];
		value: string;
		busy?: boolean;
		onselect: (value: string) => void;
	} = $props();
</script>

<div class="strip" role="group" aria-label={label}>
	{#each options as opt (opt.value)}
		<button
			type="button"
			class="seg"
			class:on={value === opt.value}
			aria-pressed={value === opt.value}
			aria-disabled={busy}
			onclick={() => {
				if (busy || value === opt.value) return;
				onselect(opt.value);
			}}>{opt.label}</button
		>
	{/each}
</div>

<style>
	.strip {
		display: inline-flex;
		max-width: 100%;
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		overflow: hidden;
	}
	.seg {
		flex: 1 1 auto;
		min-height: var(--hit);
		min-width: var(--hit);
		padding: 0 var(--space-4);
		border: 0;
		background: transparent;
		color: var(--text);
		font: var(--t-body);
		cursor: pointer;
		white-space: nowrap;
	}
	.seg + .seg {
		border-left: 1px solid var(--control-line);
	}
	.seg.on {
		background: var(--text-strong);
		color: var(--bg);
		font-weight: 600;
	}
	.seg[aria-disabled='true'] {
		cursor: progress;
	}
	.seg:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: -4px;
	}
	.seg.on:focus-visible {
		outline-color: var(--bg);
	}
	@media (max-width: 767px) {
		.strip {
			display: flex;
			width: 100%;
		}
		.seg {
			padding: 0 var(--space-2);
		}
	}
</style>
