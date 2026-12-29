<script lang="ts">
	/**
	 * The "Column" field of a filter: it looks like a `Select`, and its list opens under a search
	 * box, as a table has many columns. The focus stays in the box: the arrows move through the
	 * matches, Enter picks, Escape empties the box and then closes the list.
	 */
	import { Popover } from 'bits-ui';
	import { tick } from 'svelte';
	import Icon from '../Icon.svelte';
	import { CHECK, CHEVRON_DOWN } from '../icons';
	import { step } from '../suggest';
	import { matchColumns } from './columns';

	let { value, columns, id, describedBy, invalid = false, onpick }: {
		value: string;
		columns: { id: string; label: string }[];
		/** The button's id, so the field's `<label for>` names it. */
		id?: string;
		describedBy?: string;
		invalid?: boolean;
		onpick: (id: string) => void;
	} = $props();

	const uid = $props.id();
	let open = $state(false);
	let search = $state('');
	let active = $state(0);
	let box = $state<HTMLInputElement>();
	let list = $state<HTMLElement>();
	const selected = $derived(columns.find((c) => c.id === value));
	const found = $derived(matchColumns(columns, search));

	async function show() {
		await tick();
		list?.querySelector('[data-highlighted]')?.scrollIntoView({ block: 'nearest' });
	}
	function openChanged(o: boolean) {
		search = '';
		active = Math.max(0, columns.findIndex((c) => c.id === value));
		if (o) void show();
	}
	function pick(column: string) {
		open = false;
		if (column !== value) onpick(column);
	}
	function key(event: KeyboardEvent) {
		const by = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
		if (by) {
			event.preventDefault();
			active = step(active, by, found.length);
			void show();
		} else if (event.key === 'Enter') {
			event.preventDefault();
			if (found[active]) pick(found[active].id);
		}
	}
	function escapeKey(event: KeyboardEvent) {
		if (!search) return;
		event.preventDefault();
		search = '';
		active = 0;
	}
</script>

<Popover.Root bind:open onOpenChange={openChanged}>
	<Popover.Trigger {id}>
		{#snippet child({ props })}
			<button {...props} type="button" role="combobox" class="ui-field" aria-invalid={invalid ? 'true' : undefined} aria-describedby={describedBy} title={selected?.label}>
				<span class="ui-value">{selected?.label ?? 'Choose…'}</span>
				<span class="ui-chevron"><Icon path={CHEVRON_DOWN} /></span>
			</button>
		{/snippet}
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content
			class="ui-panel ui-list column-picker"
			aria-label="Choose a column"
			align="start"
			sideOffset={4}
			collisionPadding={8}
			onOpenAutoFocus={(e: Event) => {
				e.preventDefault();
				box?.focus();
			}}
			onEscapeKeydown={escapeKey}
		>
			<input
				bind:this={box}
				bind:value={search}
				class="input"
				type="search"
				placeholder="Search columns"
				aria-label="Search columns"
				aria-controls="{uid}-list"
				aria-activedescendant={found[active] ? `${uid}-${found[active].id}` : undefined}
				autocomplete="off"
				oninput={() => (active = 0)}
				onkeydown={key}
			/>
			<div bind:this={list} id="{uid}-list" class="options" role="listbox" aria-label="Columns">
				{#each found as c, i (c.id)}
					<!-- The keys are handled by the search box, which keeps the focus. -->
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<div id="{uid}-{c.id}" class="ui-item" role="option" tabindex={-1} aria-selected={c.id === value} data-highlighted={i === active ? '' : undefined} onpointermove={() => (active = i)} onclick={() => pick(c.id)}>
						<span class="ui-value">{c.label}</span>
						{#if c.id === value}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
					</div>
				{/each}
			</div>
			{#if !found.length}<p class="ui-empty none" role="status">No columns match</p>{/if}
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	/* The box stays put; only the names under it scroll. */
	:global(.ui-list.column-picker) {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		width: max(var(--bits-popover-anchor-width), 14rem);
		max-height: min(20rem, 60vh, var(--bits-popover-content-available-height));
		overflow: hidden;
	}
	.input {
		flex: none;
		width: 100%;
	}
	.options {
		min-height: 0;
		overflow-y: auto;
	}
	.none {
		margin: 0;
	}
</style>
