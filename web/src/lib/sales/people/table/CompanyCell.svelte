<script lang="ts">
	/**
	 * The Company cell's editor: type to search the companies this person may use, pick one, make a
	 * new one from the typed name, or take the company away.
	 *
	 * Rule R1: after a company change a lead's owner is the company's owner. A rep only sees (and
	 * so only picks) their own companies, or makes a new one they then own. Someone who sees the
	 * whole team may pick a company another rep owns; the lead then moves to that rep in the same
	 * save, and this editor says so first ("Arjun moves to Rina, who owns Lumen Audio").
	 */
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { gridKey } from '$lib/ui/table/keys';
	import type { CompanyValue, PersonRow } from './columns';
	import { companyMoveSentence } from './query';

	interface Found {
		id: string;
		name: string;
		owner_id: string | null;
		owner_name: string | null;
		people_count?: number;
	}
	type Choice = { kind: 'company'; company: Found } | { kind: 'new'; name: string } | { kind: 'none' };

	let { row, canSeeAll, editor }: {
		row: PersonRow;
		canSeeAll: boolean;
		editor: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	const uid = $props.id();
	let query = $state('');
	let found = $state<Found[]>([]);
	let failed = $state(false);
	let active = $state(0);
	let input = $state<HTMLInputElement>();
	let box = $state({ top: 0, left: 0, width: 240 });
	let done = false;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let asked = 0;

	const typed = $derived(query.trim());
	const choices = $derived.by<Choice[]>(() => {
		const out: Choice[] = found.filter((c) => c.id !== row.company_id).map((company) => ({ kind: 'company', company }));
		if (typed && !found.some((c) => c.name.toLowerCase() === typed.toLowerCase())) out.push({ kind: 'new', name: typed });
		if (row.company_id || row.company_name) out.push({ kind: 'none' });
		return out;
	});
	$effect(() => {
		if (active >= choices.length) active = Math.max(0, choices.length - 1);
	});

	async function search(q: string) {
		const mine = ++asked;
		try {
			const res = await api(fetch, `/api/sales/companies?${new URLSearchParams({ q, limit: '8' })}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as { items: Found[] };
			if (mine === asked) (found = page.items, (failed = false));
		} catch {
			if (mine === asked) failed = true;
		}
	}
	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => void search(typed), 200);
	}

	onMount(() => {
		const r = input?.getBoundingClientRect();
		if (r) box = { top: r.bottom + 2, left: r.left, width: Math.max(260, r.width) };
		input?.focus();
		void search('');
		return () => clearTimeout(timer);
	});

	const words = (c: Choice): string =>
		c.kind === 'company' ? c.company.name : c.kind === 'new' ? `Make a new company: ${c.name}` : 'No company';
	const hint = (c: Choice): string => {
		if (c.kind !== 'company') return '';
		const parts = [canSeeAll ? (c.company.owner_name ?? 'Unassigned') : '', c.company.people_count !== undefined ? `${c.company.people_count} ${c.company.people_count === 1 ? 'person' : 'people'}` : ''];
		return parts.filter(Boolean).join(' · ');
	};

	async function pick(i: number) {
		const c = choices[i];
		if (!c || done) return;
		done = true;
		if (c.kind === 'none') return editor.save(null, 'stay');
		if (c.kind === 'new') return editor.save({ id: null, name: c.name } satisfies CompanyValue, 'stay');
		// Said before saving: this company's owner gets the lead.
		const said = canSeeAll ? companyMoveSentence(row.name, row.owner_name ?? null, c.company.owner_name ?? null, c.company.name) : null;
		if (said && c.company.owner_id !== row.owner_id) {
			const ok = await confirmAction({ title: said, body: 'A person always has the same owner as their company.', confirmLabel: 'Save' });
			if (!ok) return editor.cancel();
		}
		editor.save({ id: c.company.id, name: c.company.name } satisfies CompanyValue, 'stay');
	}

	function key(e: KeyboardEvent) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			active = Math.min(choices.length - 1, active + 1);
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
			editor.cancel();
		} else if (a.type === 'save') void pick(active);
	}
</script>

<input
	bind:this={input}
	bind:value={query}
	oninput={typing}
	class="input cell-input"
	type="text"
	role="combobox"
	aria-label="Company, search or make a new one"
	aria-expanded="true"
	aria-controls={`${uid}-list`}
	aria-activedescendant={choices[active] ? `${uid}-o${active}` : undefined}
	placeholder={row.company_name ?? 'Search companies'}
	autocomplete="off"
	onkeydown={key}
	onblur={() => !done && setTimeout(() => !done && ((done = true), editor.cancel()), 150)}
/>
<ul id={`${uid}-list`} class="list ui-panel" role="listbox" aria-label="Companies" style:top={`${box.top}px`} style:left={`${box.left}px`} style:min-width={`${box.width}px`}>
	{#each choices as c, i (c.kind === 'company' ? c.company.id : c.kind)}
		<li id={`${uid}-o${i}`} role="option" aria-selected="false" class:active={i === active} onmousedown={(e) => (e.preventDefault(), void pick(i))}>
			<span>{words(c)}</span>{#if hint(c)}<span class="hint">{hint(c)}</span>{/if}
		</li>
	{:else}
		<li class="none" role="presentation">{failed ? 'The companies could not be loaded.' : 'Type a name to search or make a company'}</li>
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
	.hint,
	.none {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
