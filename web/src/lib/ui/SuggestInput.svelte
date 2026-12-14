<script lang="ts">
	/**
	 * SuggestInput: a text field that takes any text and offers the known names under it, drawn
	 * like every other list of the app (never the browser's own suggestion list). Use it where a
	 * new name is as welcome as a known one; use `Combobox` where only known ones may be chosen.
	 *
	 * ```svelte
	 * <Field label="Client">
	 *   {#snippet children(a)}<SuggestInput bind:value={client} options={names} {...a.input} />{/snippet}
	 * </Field>
	 * ```
	 *
	 * Arrow keys walk the list, Enter takes the highlighted name, Escape closes the list (and only
	 * the list). Typing on is always allowed.
	 */
	import type { HTMLInputAttributes } from 'svelte/elements';
	import { step, suggestions } from './suggest';

	let { value = $bindable(''), options, label, ...rest }: {
		value?: string;
		/** The known names. */
		options: string[];
		/** An accessible name when no `<label for>` names the field. */
		label?: string;
	} & Omit<HTMLInputAttributes, 'value' | 'role' | 'list'> = $props();

	const uid = $props.id();
	let open = $state(false);
	let active = $state(-1);
	const shown = $derived(suggestions(options, value));
	const showing = $derived(open && shown.length > 0);

	function choose(name: string) {
		value = name;
		open = false;
		active = -1;
	}
	function onkeydown(event: KeyboardEvent) {
		if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			if (shown.length === 0) return;
			event.preventDefault();
			active = showing ? step(active, event.key === 'ArrowDown' ? 1 : -1, shown.length) : event.key === 'ArrowDown' ? 0 : shown.length - 1;
			open = true;
		} else if (event.key === 'Enter' && showing && active >= 0) {
			// Takes the name; the form is not sent by this Enter.
			event.preventDefault();
			choose(shown[active]);
		} else if (event.key === 'Escape' && showing) {
			event.preventDefault();
			event.stopPropagation();
			open = false;
			active = -1;
		}
	}
</script>

<div class="suggest">
	<input
		{...rest}
		class="input"
		type="text"
		role="combobox"
		autocomplete="off"
		aria-label={label}
		aria-autocomplete="list"
		aria-expanded={showing}
		aria-controls="{uid}-list"
		aria-activedescendant={showing && active >= 0 ? `${uid}-${active}` : undefined}
		bind:value
		oninput={() => {
			open = true;
			active = -1;
		}}
		onfocus={() => (open = true)}
		onclick={() => (open = true)}
		onblur={() => {
			open = false;
			active = -1;
		}}
		{onkeydown}
	/>
	{#if showing}
		<!-- A press on a name must not take the focus from the field first (that would close the list). -->
		<ul class="ui-panel ui-list" role="listbox" id="{uid}-list" aria-label={label ?? 'Known names'} data-state="open">
			{#each shown as name, i (`${i}:${name}`)}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<li
					class="ui-item"
					role="option"
					id="{uid}-{i}"
					aria-selected={i === active}
					data-highlighted={i === active ? '' : undefined}
					onpointerdown={(e) => e.preventDefault()}
					onpointermove={() => (active = i)}
					onclick={() => choose(name)}
				>
					{name}
				</li>
			{/each}
		</ul>
	{/if}
</div>

<style>
	.suggest {
		position: relative;
	}
	ul {
		position: absolute;
		inset: calc(100% + 4px) 0 auto;
		margin: 0;
		list-style: none;
	}
</style>
