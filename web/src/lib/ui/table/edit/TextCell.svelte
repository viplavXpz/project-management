<script lang="ts">
	/**
	 * The text editor in a cell (also numbers). Typing into a selected cell starts it with that
	 * character; Enter saves and moves down (Shift+Enter up), Tab right (Shift+Tab left), Escape
	 * cancels; leaving the box saves. Nothing is sent when nothing changed.
	 */
	import { onMount } from 'svelte';
	import { gridKey } from '../keys';

	let { value, typed = '', label, numeric = false, onsave, oncancel }: {
		value: string;
		typed?: string;
		label: string;
		numeric?: boolean;
		onsave: (value: string | number | null, move: 'down' | 'up' | 'left' | 'right' | 'stay') => void;
		oncancel: () => void;
	} = $props();

	// The cell's value when the editor opened (the editor is rebuilt for each edit).
	const original = (() => value)();
	// The editor is mounted fresh for each edit, so the first `typed` is the intended start.
	// svelte-ignore state_referenced_locally
	let text = $state(typed !== '' ? typed : original);
	let input = $state<HTMLInputElement>();
	let done = false;
	let invalid = $state(false);

	onMount(() => {
		input?.focus();
		if (typed !== '') input?.setSelectionRange(text.length, text.length);
		else input?.select();
	});

	function finish(move: 'down' | 'up' | 'left' | 'right' | 'stay', blur = false): void {
		if (done) return;
		const t = text.trim();
		if (t === original.trim()) {
			done = true;
			oncancel();
			return;
		}
		if (numeric) {
			if (t === '') {
				done = true;
				onsave(null, move);
				return;
			}
			const n = Number(t);
			if (!Number.isFinite(n)) {
				if (blur) {
					done = true;
					oncancel();
				} else invalid = true;
				return;
			}
			done = true;
			onsave(n, move);
			return;
		}
		done = true;
		onsave(t, move);
	}

	function key(e: KeyboardEvent) {
		const a = gridKey(e, { editing: true, editable: true });
		if (!a) return;
		e.preventDefault();
		e.stopPropagation();
		if (a.type === 'cancel') {
			done = true;
			oncancel();
		} else if (a.type === 'save') finish(a.move);
	}
</script>

<input
	bind:this={input}
	bind:value={text}
	class="input cell-input"
	type="text"
	inputmode={numeric ? 'numeric' : undefined}
	aria-label={label}
	aria-invalid={invalid ? 'true' : undefined}
	onkeydown={key}
	onblur={() => finish('stay', true)}
/>
{#if invalid}<span class="bad" role="alert">Enter a number.</span>{/if}

<style>
	.bad {
		font: var(--t-tiny);
		color: var(--danger);
	}
	.cell-input {
		width: 100%;
		min-height: 36px;
		margin: 0;
	}
</style>
