<script lang="ts">
	/**
	 * A picker in a cell: a search box with a list under it. Arrows move, typing narrows the list,
	 * Enter picks and moves down, Tab picks and moves right, Escape cancels. The list is drawn at
	 * the cell's place on the screen, so the table's own scrolling never clips it.
	 */
	import { onMount } from 'svelte';
	import { gridKey } from '../keys';
	import type { Option } from '../../types';

	let { value, options, label, emptyLabel, typed = '', onsave, oncancel }: {
		value: string;
		/** The key that started the edit: it is the first letter of the search. */
		typed?: string;
		options: Option[];
		label: string;
		/** Offer "No owner" and the like: picks the empty value (''). */
		emptyLabel?: string;
		onsave: (value: string, move: 'down' | 'up' | 'left' | 'right' | 'stay') => void;
		oncancel: () => void;
	} = $props();

	const uid = $props.id();
	let query = $state((() => typed)());
	let input = $state<HTMLInputElement>();
	let box = $state<{ top: number; left: number; width: number }>({ top: 0, left: 0, width: 220 });
	let done = false;

	const all = $derived<Option[]>(emptyLabel ? [{ value: '', label: emptyLabel }, ...options] : options);
	const shown = $derived.by(() => {
		const q = query.trim().toLowerCase();
		return q ? all.filter((o) => o.label.toLowerCase().includes(q) || o.hint?.toLowerCase().includes(q)) : all;
	});
	// Mounted fresh for each edit: the list starts on the current value.
	// svelte-ignore state_referenced_locally
	let active = $state(Math.max(0, all.findIndex((o) => o.value === value)));
	$effect(() => {
		if (active >= shown.length) active = Math.max(0, shown.length - 1);
	});

	onMount(() => {
		// Under the cell itself (its padding included), not under the box inside it.
		const r = (input?.closest('[role="gridcell"]') ?? input)?.getBoundingClientRect();
		if (r) box = { top: r.bottom + 2, left: r.left, width: Math.max(220, r.width) };
		input?.focus();
	});

	function pick(i: number, move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		const o = shown[i];
		if (!o || o.disabled || done) return;
		done = true;
		if (o.value === value) oncancel();
		else onsave(o.value, move);
	}

	function key(e: KeyboardEvent) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			active = Math.min(shown.length - 1, active + 1);
			return;
		}
		if (e.key === 'ArrowUp') {
			e.preventDefault();
			active = Math.max(0, active - 1);
			return;
		}
		const a = gridKey(e, { editing: true, editable: true });
		if (!a) return;
		e.preventDefault();
		e.stopPropagation();
		if (a.type === 'cancel') {
			done = true;
			oncancel();
		} else if (a.type === 'save') pick(active, a.move);
	}
</script>

<input
	bind:this={input}
	bind:value={query}
	class="input cell-input"
	type="text"
	role="combobox"
	aria-label={label}
	aria-expanded="true"
	aria-controls={`${uid}-list`}
	aria-activedescendant={shown[active] ? `${uid}-o${active}` : undefined}
	placeholder={all.find((o) => o.value === value)?.label ?? 'Search'}
	autocomplete="off"
	onkeydown={key}
	onblur={() => !done && setTimeout(() => !done && ((done = true), oncancel()), 150)}
/>
<ul id={`${uid}-list`} class="list ui-panel" role="listbox" aria-label={label} style:top={`${box.top}px`} style:left={`${box.left}px`} style:min-width={`${box.width}px`}>
	{#each shown as o, i (o.value)}
		<li id={`${uid}-o${i}`} role="option" aria-selected={o.value === value} aria-disabled={o.disabled} class:active={i === active} onmousedown={(e) => (e.preventDefault(), pick(i, 'stay'))}>
			<span>{o.label}</span>{#if o.hint}<span class="hint">{o.hint}</span>{/if}
		</li>
	{:else}
		<li class="none" role="presentation">No match</li>
	{/each}
</ul>

<style>
	.cell-input {
		width: 100%;
		min-height: 36px;
		margin: 0;
	}
	.list {
		position: fixed;
		z-index: var(--z-popover);
		max-height: 260px;
		margin: 0;
		padding: var(--space-1);
		overflow-y: auto;
		list-style: none;
	}
	li {
		display: flex;
		flex-direction: column;
		min-height: 36px;
		justify-content: center;
		padding: 0 var(--space-3);
		border-radius: var(--radius-s);
		color: var(--text-strong);
		cursor: pointer;
	}
	li.active {
		background: var(--surface-3);
	}
	li[aria-selected='true'] {
		font: var(--t-strong);
	}
	.hint,
	.none {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
