<script lang="ts">
	/**
	 * Combobox: type to search a list, then pick (Bits UI Combobox underneath). The people picker:
	 * "assign an artist", "add a client member", any list too long to scan.
	 *
	 * Single choice by default (`bind:value`, a string). With `multiple`, bind `values` (a string
	 * array); the chosen ones show as buttons under the field that remove them.
	 *
	 * The list filters as you type on the label and the hint (name and email). For a list that
	 * lives on the server, pass `onsearch` and update `options` yourself: the wrapper then does
	 * not filter.
	 *
	 * ```svelte
	 * <label for="artist">Artist</label>
	 * <Combobox id="artist" bind:value={artist}
	 *   options={people.map((p) => ({ value: p.id, label: p.name, hint: p.email }))} />
	 * ```
	 *
	 * Name it with `<label for={id}>` or `label`. Arrow keys move through the list, Enter picks,
	 * Escape closes. With `name` it submits in a plain `<form>`.
	 */
	import { Combobox } from 'bits-ui';
	import Icon from './Icon.svelte';
	import { CHECK, CHEVRON_DOWN, CLOSE } from './icons';
	import type { Option } from './types';

	let {
		value = $bindable(''),
		values = $bindable([]),
		multiple = false,
		options,
		id,
		label,
		name,
		placeholder = 'Search…',
		emptyText = 'No match',
		disabled = false,
		required = false,
		invalid = false,
		describedBy,
		onsearch,
		onValueChange
	}: {
		/** Single mode: the chosen option's value, '' for none. */
		value?: string;
		/** Multiple mode: the chosen values. */
		values?: string[];
		multiple?: boolean;
		options: Option[];
		/** The id of the text field, so a `<label for>` can name it. */
		id?: string;
		/** An accessible name when there is no `<label for>`. */
		label?: string;
		name?: string;
		placeholder?: string;
		/** Said when nothing matches. */
		emptyText?: string;
		disabled?: boolean;
		required?: boolean;
		invalid?: boolean;
		describedBy?: string;
		/** Server-side search: called with the typed text; the wrapper stops filtering. */
		onsearch?: (text: string) => void;
		/** Single mode: called with the new value. Multiple mode: with the new array. */
		onValueChange?: (value: string | string[]) => void;
	} = $props();

	/** What the person typed (not the label of the chosen option shown in the field). */
	let typed = $state('');

	const shown = $derived.by(() => {
		const q = typed.trim().toLowerCase();
		if (onsearch || !q) return options;
		return options.filter((o) => o.label.toLowerCase().includes(q) || (o.hint ?? '').toLowerCase().includes(q));
	});
	const chosen = $derived(options.filter((o) => values.includes(o.value)));

	function typedInto(event: Event & { currentTarget: HTMLInputElement }) {
		typed = event.currentTarget.value;
		onsearch?.(typed);
	}
	function openChanged(open: boolean) {
		if (!open) {
			typed = '';
			onsearch?.('');
		}
	}
	function remove(v: string) {
		values = values.filter((x) => x !== v);
		onValueChange?.(values);
	}
</script>

{#snippet field()}
	<div class="ui-combo">
		<Combobox.Input
			{id}
			class="ui-field"
			{placeholder}
			aria-label={label}
			aria-invalid={invalid ? 'true' : undefined}
			aria-describedby={describedBy}
			aria-required={required ? 'true' : undefined}
			oninput={typedInto}
			autocomplete="off"
			defaultValue={multiple ? '' : (options.find((o) => o.value === value)?.label ?? '')}
		/>
		<Combobox.Trigger class="ui-combo__toggle" tabindex={-1} aria-label="Show options">
			<span class="ui-chevron"><Icon path={CHEVRON_DOWN} /></span>
		</Combobox.Trigger>
	</div>
	<Combobox.Portal>
		<Combobox.Content class="ui-panel ui-list" sideOffset={4} collisionPadding={8}>
			<Combobox.Viewport>
				{#each shown as option (option.value)}
					<Combobox.Item value={option.value} label={option.label} disabled={option.disabled} class="ui-item">
						{#snippet children({ selected })}
							<span>
								{option.label}
								{#if option.hint}<span class="ui-item__hint">{option.hint}</span>{/if}
							</span>
							{#if selected}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
						{/snippet}
					</Combobox.Item>
				{:else}
					<p class="ui-empty" role="status">{emptyText}</p>
				{/each}
			</Combobox.Viewport>
		</Combobox.Content>
	</Combobox.Portal>
{/snippet}

{#if multiple}
	{#if chosen.length}
		<ul class="ui-chips" aria-label="Chosen">
			{#each chosen as option (option.value)}
				<li>
					<button type="button" class="ui-chip" {disabled} onclick={() => remove(option.value)}>
						{option.label}
						<span class="sr-only">, remove</span>
						<Icon path={CLOSE} size={16} />
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	<Combobox.Root type="multiple" bind:value={values} items={options} {name} {disabled} {required} onOpenChange={openChanged} onValueChange={(v) => onValueChange?.(v)}>
		{@render field()}
	</Combobox.Root>
{:else}
	<Combobox.Root type="single" bind:value items={options} {name} {disabled} {required} onOpenChange={openChanged} onValueChange={(v) => onValueChange?.(v)}>
		{@render field()}
	</Combobox.Root>
{/if}
