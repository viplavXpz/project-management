<script lang="ts">
	/**
	 * InlineEdit: text at rest, the field when pressed, saved by itself. Text saves on Enter or on
	 * leaving the field (on a phone in a sheet with Save); pickers save on choosing. Escape cancels.
	 * The toast offers Undo, which sends the old value the same way.
	 *
	 * ```svelte
	 * <InlineEdit as="text" label="Milestone name" value={m.name} save={(name) => patch(m, { name })}
	 *   done={(name) => `Renamed to ${name}`} />
	 * <InlineEdit as="dates" label="Dates of Modelling" value={{ start: m.start, end: m.end }} save={...} />
	 * <InlineEdit as="person" label="Person on Modelling" value={m.person ?? ''} options={people} save={...} />
	 * <InlineEdit as="people" label="People on Modelling" value={m.people} options={people} save={...} />
	 * <InlineEdit as="status" label="Status of Modelling" value={t.status} states={['not_started', 'in_progress', 'done']} save={...} />
	 * ```
	 *
	 * `save` gets the new value and returns the `Response` of the call; errors are worded like
	 * everywhere (`messages` for this field's own codes), shown under the field, with the typed
	 * text kept. Saves wait for each other and none is dropped: each InlineEdit has its own queue,
	 * or pass one `queue={createQueue()}` to all edits of one row.
	 *
	 * Not for anything the client is told or that cannot be undone: that needs `confirmAction`.
	 */
	import { tick, untrack } from 'svelte';
	import { Popover } from 'bits-ui';
	import { rowDay } from '$lib/format';
	import DatePicker from './DatePicker.svelte';
	import DateRangePicker from './DateRangePicker.svelte';
	import Dialog from './Dialog.svelte';
	import Icon from './Icon.svelte';
	import Status from './Status.svelte';
	import { CHECK, type StatusKind } from './icons';
	import { createMutator, messageOf } from './mutate.svelte';
	import { createQueue } from './queue';
	import { toast } from './toast.svelte';
	import type { DayRange, Option } from './types';

	type Value = string | string[] | DayRange;

	interface Common<T> {
		/** What this is, with its thing: "Milestone name", "Dates of Modelling". */
		label: string;
		value: T;
		save: (value: T) => Promise<Response | null>;
		/** The toast, default "Saved". A `save` that answers null was given up by the person (a
		 *  question they said no to): the old value comes back and nothing is said. */
		done?: string | ((value: T) => string);
		/** Offer Undo (default). Off only when the opposite change is refused by the rules. */
		undo?: boolean;
		/** Sentences for this field's own error codes. */
		messages?: Record<string, string>;
		/** Plain text, not editable (no permission). */
		readonly?: boolean;
		/** Shown at rest while there is no value: "Add a person". */
		placeholder?: string;
		queue?: ReturnType<typeof createQueue>;
		testid?: string;
		/** The `data-guide` mark a walk-through points at. */
		guide?: string;
	}
	type Props =
		| (Common<string> & { as: 'text'; required?: boolean; maxlength?: number })
		| (Common<string> & { as: 'date'; min?: string; max?: string })
		| (Common<DayRange> & { as: 'dates'; min?: string; max?: string })
		| (Common<string> & { as: 'person'; options: Option[]; required?: boolean })
		| (Common<string[]> & { as: 'people'; options: Option[] })
		| (Common<StatusKind> & { as: 'status'; states: StatusKind[] });

	let props: Props = $props();

	const uid = $props.id();
	const mutator = createMutator();
	const ownQueue = createQueue();

	/** The newest value not yet confirmed by the page's data. */
	let pending = $state<{ value: Value } | null>(null);
	let waiting = 0;
	let slow = $state(false);
	let message = $state('');
	let editing = $state(false);
	let sheet = $state(false);
	let typed = $state('');
	let picked = $state<string[]>([]);
	let listOpen = $state(false);
	let rest = $state<HTMLButtonElement>();

	const value = $derived<Value>(pending ? pending.value : props.value);
	const options = $derived(props.as === 'person' || props.as === 'people' ? props.options : []);
	const text = $derived.by(() => {
		if (props.as === 'person' || props.as === 'people') {
			const ids = props.as === 'people' ? (value as string[]) : [value as string];
			return options.filter((o) => ids.includes(o.value)).map((o) => o.label).join(', ');
		}
		return props.as === 'text' ? (value as string) : restText(value);
	});

	function restText(v: Value): string {
		if (typeof v === 'string') return rowDay(v);
		const r = v as DayRange;
		if (!r.start || !r.end) return '';
		return r.start === r.end ? rowDay(r.start) : `${rowDay(r.start)} to ${rowDay(r.end)}`;
	}

	const same = (a: Value, b: Value) => JSON.stringify(a) === JSON.stringify(b);

	async function commit(next: Value, { undoing = false } = {}): Promise<void> {
		const before = $state.snapshot(value) as Value;
		// Undo always goes out: the page may still show the old value it goes back to.
		if (!undoing && same(next, before)) return;
		message = '';
		pending = { value: next };
		waiting += 1;
		const timer = setTimeout(() => (slow = true), 400);
		let givenUp = false;
		const result = await (props.queue ?? ownQueue)(() =>
			mutator.run(
				async () => {
					const res = await (props.save as (v: Value) => Promise<Response | null>)(next);
					givenUp = res === null;
					return res ?? new Response('{}', { status: 422 });
				},
				{ messages: props.messages, trigger: rest ?? null }
			)
		);
		clearTimeout(timer);
		waiting -= 1;
		if (waiting === 0) {
			slow = false;
			pending = null;
		}
		if (givenUp) return;
		if (result.status === 'ok') {
			const done = props.done as string | ((v: Value) => string) | undefined;
			const words = undoing ? 'Undone' : typeof done === 'function' ? done(next) : (done ?? 'Saved');
			toast(words, { undo: undoing || props.undo === false ? undefined : () => void commit(before, { undoing: true }) });
			return;
		}
		message = messageOf(result);
		// The typed text is kept. A field that is open again already is left as it is.
		if (props.as === 'text' && !editing && !undoing) {
			typed = next as string;
			const mine = document.activeElement === rest || document.activeElement === document.body;
			await openText(mine);
		}
	}

	// ---- text ----
	async function openText(focus = true) {
		sheet = window.matchMedia('(max-width: 767px)').matches;
		editing = true;
		if (sheet || !focus) return;
		await tick();
		const field = document.getElementById(`${uid}-i`) as HTMLInputElement | null;
		field?.focus();
		field?.select();
	}
	function startText() {
		typed = value as string;
		message = '';
		void openText();
	}
	async function closeText(refocus: boolean) {
		editing = false;
		await tick();
		if (refocus) rest?.focus();
	}
	async function saveText(refocus: boolean) {
		if (!editing) return;
		const next = typed.trim();
		const required = props.as === 'text' && props.required !== false;
		if (!next && required) {
			await closeText(refocus);
			message = `${props.label} cannot be empty. The old one is kept.`;
			return;
		}
		await closeText(refocus);
		void commit(next);
	}
	function textKey(event: KeyboardEvent) {
		if (event.key === 'Enter' && !event.isComposing) {
			event.preventDefault();
			void saveText(true);
		} else if (event.key === 'Escape') {
			event.preventDefault();
			event.stopPropagation();
			message = '';
			void closeText(true);
		}
	}

	// ---- people ----
	function listChanged(open: boolean) {
		if (open) picked = [...(props.as === 'people' ? (value as string[]) : [value as string])].filter(Boolean);
		else if (props.as === 'people') void commit($state.snapshot(picked));
	}
	function pick(v: string) {
		if (props.as === 'people') {
			picked = picked.includes(v) ? picked.filter((x) => x !== v) : [...picked, v];
			return;
		}
		listOpen = false;
		const clear = v === value && props.as === 'person' && props.required === false;
		void commit(clear ? '' : v);
	}
	function listKey(event: KeyboardEvent) {
		const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
		if (!step) return;
		event.preventDefault();
		const all = [...(event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('button')];
		const at = all.indexOf(document.activeElement as HTMLElement);
		all[(at + step + all.length) % all.length]?.focus();
	}

	// ---- dates ---- (a local copy, so a half-chosen range is dropped when the picker closes)
	let range = $state<DayRange>({ start: '', end: '' });
	let day = $state('');
	$effect.pre(() => {
		const v = value;
		untrack(() => {
			if (props.as === 'dates') range = { ...(v as DayRange) };
			if (props.as === 'date') day = v as string;
		});
	});
</script>

<div class="inline" class:slow data-testid={props.testid} data-guide={props.guide} data-inline-open={editing ? '' : undefined}>
	{#if props.readonly}
		<span>{#if props.as === 'status'}<Status kind={value as StatusKind} />{:else}{text || '–'}{/if}</span>
	{:else if props.as === 'text'}
		{#if editing && !sheet}
			<input
				id="{uid}-i"
				class="input edit"
				aria-label={props.label}
				aria-invalid={message ? 'true' : undefined}
				aria-describedby={message ? `${uid}-m` : undefined}
				maxlength={props.maxlength}
				autocomplete="off"
				bind:value={typed}
				onkeydown={textKey}
				onblur={() => saveText(false)}
			/>
		{:else}
			<button
				type="button"
				class="rest"
				class:none={!text}
				aria-label="{text || props.placeholder || 'Empty'}, change {props.label}"
				aria-describedby={message ? `${uid}-m` : undefined}
				bind:this={rest}
				onclick={startText}
				onkeydown={(e) => {
					if (e.key === 'F2') startText();
				}}><span>{text || props.placeholder || 'Add'}</span></button
			>
		{/if}
		{#if sheet}
			<Dialog bind:open={editing} title={props.label} size="sm" returnFocus={() => rest}>
				<form
					onsubmit={(e) => {
						e.preventDefault();
						void saveText(false);
					}}
				>
					<input
						class="input"
						aria-label={props.label}
						aria-invalid={message ? 'true' : undefined}
						aria-describedby={message ? `${uid}-sm` : undefined}
						maxlength={props.maxlength}
						autocomplete="off"
						enterkeyhint="done"
						bind:value={typed}
					/>
					{#if message}<p class="msg" id="{uid}-sm" role="alert">{message}</p>{/if}
					<div class="ui-dialog__actions">
						<button type="button" class="btn quiet" onclick={() => (editing = false)}>Cancel</button>
						<button type="submit" class="btn">Save</button>
					</div>
				</form>
			</Dialog>
		{/if}
	{:else if props.as === 'status'}
		<Status kind={value as StatusKind} label={props.label} options={props.states} onchange={(k) => void commit(k)} />
	{:else if props.as === 'dates'}
		<DateRangePicker
			look="inline"
			text={text || props.placeholder}
			label={props.label}
			min={props.min}
			max={props.max}
			describedBy={message ? `${uid}-m` : undefined}
			bind:value={range}
			onValueChange={(v) => {
				if (v.start && v.end) void commit({ ...v });
			}}
			onclose={() => {
				if (!range.start || !range.end) range = { ...(value as DayRange) };
			}}
		/>
	{:else if props.as === 'date'}
		<DatePicker
			look="inline"
			text={text || props.placeholder}
			label={props.label}
			min={props.min}
			max={props.max}
			describedBy={message ? `${uid}-m` : undefined}
			bind:value={day}
			onValueChange={(v) => void commit(v)}
		/>
	{:else}
		<Popover.Root bind:open={listOpen} onOpenChange={listChanged}>
			<Popover.Trigger
				class="ui-inline {text ? '' : 'none'}"
				aria-label="{text || props.placeholder || 'Nobody'}, change {props.label}"
				aria-describedby={message ? `${uid}-m` : undefined}
				bind:ref={() => rest ?? null, (el) => (rest = (el as HTMLButtonElement) ?? undefined)}
			>
				<span>{text || props.placeholder || 'Nobody'}</span>
			</Popover.Trigger>
			<Popover.Portal>
				<Popover.Content class="ui-panel ui-list" role="dialog" aria-label={props.label} sideOffset={4} align="start" collisionPadding={8}>
					<!-- svelte-ignore a11y_no_static_element_interactions -->
					<div onkeydown={listKey}>
						{#each options as o (o.value)}
							<button type="button" class="ui-item pick" aria-pressed={picked.includes(o.value)} disabled={o.disabled} onclick={() => pick(o.value)}>
								<span>{o.label}{#if o.hint}<span class="ui-item__hint">{o.hint}</span>{/if}</span>
								{#if picked.includes(o.value)}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
							</button>
						{/each}
					</div>
				</Popover.Content>
			</Popover.Portal>
		</Popover.Root>
	{/if}
	{#if message && !(sheet && editing)}<p class="msg" id="{uid}-m" role="alert">{message}</p>{/if}
</div>

<style>
	.inline {
		min-width: 0;
		transition: opacity var(--fast);
	}
	.slow {
		opacity: 0.6;
	}
	.rest {
		display: flex;
		align-items: center;
		width: 100%;
		min-height: var(--hit);
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.rest > span {
		border-bottom: 1px dotted transparent;
	}
	.rest:hover > span,
	.rest:focus-visible > span {
		border-bottom-color: currentColor;
	}
	.none {
		color: var(--text-2);
	}
	/* The same height as at rest, so nothing jumps; the text keeps its place. */
	.edit {
		width: calc(100% + 2 * var(--space-3));
		margin-inline: calc(-1 * var(--space-3));
	}
	.pick {
		width: 100%;
		border: 0;
		background: none;
		font: inherit;
		text-align: start;
	}
	.pick:hover,
	.pick:focus-visible {
		background: var(--surface-3);
	}
	.msg {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--danger);
	}
</style>
