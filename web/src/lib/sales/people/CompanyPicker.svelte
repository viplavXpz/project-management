<script lang="ts">
	/**
	 * The Company field of Add lead and Edit (review 9.3): type to see the companies that match, pick one,
	 * or choose the explicit "Create new company 'Nord'" row, so a typo never makes a second company
	 * next to "Nord Home" without the person seeing it. The same search as the table's Company cell.
	 *
	 * `value` is what is typed; `picked` is the chosen company (null: a new one, or nothing yet);
	 * `createNew` is true once "Create new company" was chosen. `matches` says whether the search
	 * found companies like the typed name (the form asks for a choice then).
	 */
	import { api } from '$lib/api/client';

	interface Found {
		id: string;
		name: string;
		people_count?: number;
	}
	type Choice = { kind: 'company'; company: Found } | { kind: 'new'; name: string };

	let {
		value = $bindable(''),
		picked = $bindable(null),
		createNew = $bindable(false),
		matches = $bindable(false),
		...rest
	}: {
		value?: string;
		picked?: { id: string; name: string } | null;
		createNew?: boolean;
		matches?: boolean;
		id?: string;
		'aria-label'?: string;
		'aria-describedby'?: string;
		'aria-invalid'?: 'true';
		'data-testid'?: string;
	} = $props();

	const uid = $props.id();
	let open = $state(false);
	let active = $state(-1);
	let found = $state<Found[]>([]);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let asked = 0;

	const typed = $derived(value.trim());
	const exact = $derived(found.find((c) => c.name.toLowerCase() === typed.toLowerCase()) ?? null);
	const choices = $derived.by<Choice[]>(() => {
		if (!typed) return [];
		const out: Choice[] = found.map((company) => ({ kind: 'company', company }));
		if (!exact) out.push({ kind: 'new', name: typed });
		return out;
	});
	const showing = $derived(open && choices.length > 0 && !picked && !createNew);
	$effect(() => {
		matches = found.length > 0 && !exact;
	});
	// An exact name is the same company: taken without asking.
	$effect(() => {
		if (exact && !picked) picked = { id: exact.id, name: exact.name };
	});

	async function search(q: string) {
		const mine = ++asked;
		if (!q) {
			found = [];
			return;
		}
		try {
			const res = await api(fetch, `/api/sales/companies?${new URLSearchParams({ q, limit: '6' })}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as { items: Found[] };
			if (mine === asked) found = page.items;
		} catch {
			if (mine === asked) found = [];
		}
	}

	function oninput(e: Event) {
		picked = null;
		createNew = false;
		open = true;
		active = -1;
		clearTimeout(timer);
		const q = (e.currentTarget as HTMLInputElement).value.trim();
		timer = setTimeout(() => void search(q), 200);
	}

	function choose(c: Choice) {
		if (c.kind === 'company') {
			picked = { id: c.company.id, name: c.company.name };
			value = c.company.name;
			createNew = false;
		} else {
			picked = null;
			createNew = true;
		}
		open = false;
		active = -1;
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			if (choices.length === 0) return;
			e.preventDefault();
			open = true;
			if (picked || createNew) {
				picked = null;
				createNew = false;
			}
			const n = choices.length;
			active = active < 0 ? (e.key === 'ArrowDown' ? 0 : n - 1) : (active + (e.key === 'ArrowDown' ? 1 : -1) + n) % n;
		} else if (e.key === 'Enter' && showing && active >= 0) {
			// Takes the choice; the form is not sent by this Enter.
			e.preventDefault();
			choose(choices[active]);
		} else if (e.key === 'Escape' && showing) {
			e.preventDefault();
			e.stopPropagation();
			open = false;
			active = -1;
		}
	}

	const hint = (c: Found) => (c.people_count !== undefined ? `${c.people_count} ${c.people_count === 1 ? 'lead' : 'leads'}` : '');
</script>

<div class="picker">
	<input
		{...rest}
		class="input"
		type="text"
		role="combobox"
		autocomplete="off"
		aria-autocomplete="list"
		aria-expanded={showing}
		aria-controls="{uid}-list"
		aria-activedescendant={showing && active >= 0 ? `${uid}-${active}` : undefined}
		bind:value
		{oninput}
		{onkeydown}
		onfocus={() => (open = true)}
		onblur={() => {
			open = false;
			active = -1;
		}}
	/>
	{#if showing}
		<ul class="ui-panel ui-list" role="listbox" id="{uid}-list" aria-label="Companies">
			{#each choices as c, i (c.kind === 'company' ? c.company.id : 'new')}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<li
					class="ui-item"
					class:new={c.kind === 'new'}
					role="option"
					id="{uid}-{i}"
					aria-selected={i === active}
					data-highlighted={i === active ? '' : undefined}
					onpointerdown={(e) => e.preventDefault()}
					onpointermove={() => (active = i)}
					onclick={() => choose(c)}
					data-testid={c.kind === 'new' ? 'company-create' : 'company-option'}
				>
					{#if c.kind === 'company'}
						<span>{c.company.name}</span>{#if hint(c.company)}<span class="ui-item__hint">{hint(c.company)}</span>{/if}
					{:else}
						<span>Create new company “{c.name}”</span>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if picked}
		<p class="said" data-testid="company-picked">Adds them to {picked.name}.</p>
	{:else if createNew && typed}
		<p class="said" data-testid="company-new">Makes a new company: {typed}.</p>
	{/if}
</div>

<style>
	.picker {
		position: relative;
		display: grid;
		gap: var(--space-1);
	}
	ul {
		position: absolute;
		inset: calc(var(--hit) + 4px) 0 auto;
		z-index: var(--z-popover);
		margin: 0;
		list-style: none;
	}
	li {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
	}
	li.new {
		font-weight: 600;
	}
	.said {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
