<script lang="ts">
	/**
	 * Select: pick one option from a list, with a custom list that is styled and reachable by
	 * keyboard, mouse and touch (Bits UI Select underneath).
	 *
	 * Use a plain native `<select class="input">` for ordinary short lists: native is accessible
	 * and the best phone experience. Use this wrapper when the list needs something native cannot
	 * do: option hints, long lists that must stay inside the screen, consistent styling in a
	 * dialog or popover, or a value the page reads as it changes.
	 *
	 * ```svelte
	 * <label for="role">Role</label>
	 * <Select id="role" bind:value={role} options={[{ value: 'lead', label: 'Lead Artist' }]} />
	 * ```
	 *
	 * Name it with a `<label for={id}>` or with `label` (an `aria-label`). With `name` it also
	 * submits in a plain `<form>`.
	 */
	import { Select } from 'bits-ui';
	import Icon from './Icon.svelte';
	import { CHECK, CHEVRON_DOWN } from './icons';
	import type { Option } from './types';

	let {
		value = $bindable(''),
		options,
		id,
		label,
		name,
		placeholder = 'Choose…',
		disabled = false,
		required = false,
		invalid = false,
		describedBy,
		inline = false,
		testid,
		typed,
		onValueChange
	}: {
		/** The chosen option's value; '' when nothing is chosen. Bind it. */
		value?: string;
		options: Option[];
		/** The id of the button, so a `<label for>` can name it. */
		id?: string;
		/** An accessible name when there is no `<label for>`. */
		label?: string;
		/** Submits the value with a surrounding form. */
		name?: string;
		/** Shown while nothing is chosen. */
		placeholder?: string;
		disabled?: boolean;
		required?: boolean;
		/** Marks the field as having a problem (red border, `aria-invalid`). */
		invalid?: boolean;
		/** Id(s) of the hint or error text that describes the field. */
		describedBy?: string;
		/** Open the list in place instead of at the end of the page: for a control inside an
		 *  element in fullscreen, where anything outside that element is not shown. */
		inline?: boolean;
		/** `data-testid` of the button. */
		testid?: string;
		/** Digits typed on the control, read as an option's value (the meeting time: "2" is 14:00),
		 *  in place of the list's own type-ahead. */
		typed?: (digits: string) => string | null;
		onValueChange?: (value: string) => void;
	} = $props();

	let open = $state(false);
	let digits = '';
	let digitsAt = 0;
	function onkeydown(e: KeyboardEvent) {
		if (!typed || e.ctrlKey || e.altKey || e.metaKey || !/^\d$/.test(e.key)) return;
		const known = (v: string | null) => (options.some((o) => o.value === v) ? v : null);
		digits = e.timeStamp - digitsAt < 1000 ? digits + e.key : e.key;
		digitsAt = e.timeStamp;
		let v = known(typed(digits));
		if (v === null) v = known(typed((digits = e.key)));
		// Handled here: the list's own type-ahead would go to "20:00" for "2".
		e.preventDefault();
		if (v === null) return;
		value = v;
		open = false;
		onValueChange?.(v);
	}

	const selected = $derived(options.find((o) => o.value === value));
</script>

<Select.Root type="single" bind:value bind:open {name} {disabled} {required} items={options} {onValueChange}>
	<Select.Trigger {id} class="ui-field" aria-label={label} aria-invalid={invalid ? 'true' : undefined} aria-describedby={describedBy} aria-required={required ? 'true' : undefined} title={selected?.label} data-testid={testid} {onkeydown}>
		<span class="ui-value" class:ui-placeholder={!selected}>{selected ? selected.label : placeholder}</span>
		<span class="ui-chevron"><Icon path={CHEVRON_DOWN} /></span>
	</Select.Trigger>
	<Select.Portal disabled={inline}>
		<Select.Content class="ui-panel ui-list" sideOffset={4} collisionPadding={8}>
			<Select.Viewport>
				{#each options as option (option.value)}
					<Select.Item value={option.value} label={option.label} disabled={option.disabled} class="ui-item" title={option.label}>
						{#snippet children({ selected: isSelected })}
							<span class="ui-item__text">
								<span class="ui-value">{option.label}</span>
								{#if option.hint}<span class="ui-item__hint">{option.hint}</span>{/if}
							</span>
							{#if isSelected}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
						{/snippet}
					</Select.Item>
				{/each}
			</Select.Viewport>
		</Select.Content>
	</Select.Portal>
</Select.Root>
