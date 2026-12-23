<script lang="ts">
	/**
	 * Find (redesign spec Part 3; Task F1): one field over the page that jumps to a page, a project,
	 * a company, a person in sales or a studio person. Opens on Ctrl K (Cmd K on a Mac), never while
	 * the caret is in a text field (A11Y-6), and from the sidebar's Find and the phone's magnifier
	 * (`openFind()`). Two letters or more list the person's own pages at once and ask
	 * `GET /api/find` after a pause; arrows move, Enter opens, Escape (or Close) closes and the
	 * focus goes back to the opener. The number of results is said in a polite live region.
	 *
	 * The kit's Dialog: the focus is trapped, the page behind is inert, `html[data-dialog-open]`
	 * hides the phone's bottom bar. A combobox with a listbox of grouped options; each option is a
	 * link, so a click (or a middle click) opens it as any link does.
	 */
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE, SEARCH, navIcon } from '$lib/ui/icons';
	import { keyStandsBack } from '$lib/ui/stand-back';
	import {
		FIND_EVENT,
		FIND_MAX,
		FIND_MIN,
		NO_RESULTS,
		bestRow,
		countWords,
		finder,
		findKey,
		flat,
		hrefOf,
		places,
		twinProjects,
		withStarted,
		type FindAnswer,
		type FindResults,
		type FindRow
	} from './find';
	import type { NavGroup } from './items';

	let {
		groups,
		settings
	}: {
		/** The person's main menu (`mainGroups`). */
		groups: NavGroup[];
		/** The person's Settings menu (`settingsGroups`). */
		settings: NavGroup[];
	} = $props();

	let open = $state(false);
	let text = $state('');
	let answer = $state<FindAnswer>({ q: '', state: 'idle', results: NO_RESULTS });
	let active = $state(-1);
	// The arrows moved since the last answer: a new answer keeps the row under them if it is there.
	let moved = false;
	// Enter was pressed before the answer to this text was in: it opens the active row once it is
	// (after a failure too, so a page still opens). Typing forgets it.
	let enterFor: string | null = null;
	let input = $state<HTMLInputElement>();
	let list = $state<HTMLElement>();

	const uid = $props.id();
	const listId = `${uid}-list`;
	const optionId = (i: number) => `${uid}-o${i}`;

	const q = $derived(text.trim());
	const asking = $derived(q.length >= FIND_MIN);
	const found = $derived(places(groups, settings, q));
	const settled = $derived(asking && answer.q === q && answer.state !== 'idle');
	// Until the answer to what is typed now is in, the last answer's rows stay on screen (so the
	// list does not collapse on each letter); they are not counted, and Enter waits for the new one.
	const results = $derived<FindResults>(answer.results);
	const rows = $derived(asking ? flat(results, found) : []);
	const failed = $derived(settled && answer.state === 'failed');
	const nothing = $derived(settled && !failed && rows.length === 0);
	// Said once the answer is in (not on each letter).
	const said = $derived(!settled ? '' : failed ? 'Find is not answering. Try again.' : countWords(rows.length));

	/** The rows in their groups, each with its place in `rows`. */
	const sections = $derived.by(() => {
		const out: { heading: string; rows: { row: FindRow; i: number }[] }[] = [];
		rows.forEach((row, i) => {
			const last = out.at(-1);
			if (last && last.heading === row.group) last.rows.push({ row, i });
			else out.push({ heading: row.group, rows: [{ row, i }] });
		});
		return out;
	});

	const search = finder(
		async (asked) => {
			const res = await api(fetch, `/api/find?q=${encodeURIComponent(asked)}`);
			if (!res.ok) throw new Error(`find ${res.status}`);
			const found = (await res.json()) as FindResults;
			// Two projects that read alike get the day each was started (the Projects list's own rule).
			const twins = twinProjects(found);
			if (twins.length === 0) return found;
			try {
				const list = await api(fetch, '/api/projects');
				if (!list.ok) return found;
				const all = (await list.json()) as { id: string; created_on?: string | null }[];
				const started = Object.fromEntries(all.filter((p) => twins.includes(p.id) && p.created_on).map((p) => [p.id, p.created_on as string]));
				return withStarted(found, started);
			} catch {
				return found;
			}
		},
		(a) => (answer = a)
	);

	// A new list (or new text): Enter opens the best row, unless the arrows chose one that is still
	// there. Then an Enter that waited for this answer opens the active row.
	let shownKeys: string[] = [];
	let shownFor = '';
	$effect(() => {
		const keys = rows.map((r) => `${r.kind}:${r.id}`);
		if (q !== shownFor || keys.join('|') !== shownKeys.join('|')) {
			const was = untrack(() => active);
			const chosen = moved && was >= 0 ? shownKeys[was] : undefined;
			shownKeys = keys;
			shownFor = q;
			const kept = chosen ? keys.indexOf(chosen) : -1;
			active = kept >= 0 ? kept : bestRow(rows, q);
			if (kept < 0) moved = false;
		}
		if (enterFor !== null && settled && enterFor === q) {
			enterFor = null;
			const row = rows[untrack(() => active)];
			if (row) go(row);
		}
	});

	// The active row stays in view as the arrows move.
	$effect(() => {
		if (active < 0 || !list) return;
		list.querySelector(`#${CSS.escape(optionId(active))}`)?.scrollIntoView({ block: 'nearest' });
	});

	function show() {
		text = '';
		enterFor = null;
		answer = { q: '', state: 'idle', results: NO_RESULTS };
		active = -1;
		moved = false;
		open = true;
	}

	function close() {
		search.stop();
		enterFor = null;
		open = false;
	}

	function typed() {
		moved = false;
		enterFor = null;
		search.type(text);
	}

	function go(row: FindRow) {
		close();
		void goto(hrefOf(row));
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.isComposing) return;
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			e.preventDefault();
			if (rows.length === 0) return;
			const step = e.key === 'ArrowDown' ? 1 : -1;
			active = active < 0 ? (step > 0 ? 0 : rows.length - 1) : (active + step + rows.length) % rows.length;
			moved = true;
		} else if (e.key === 'Enter') {
			e.preventDefault();
			if (!asking) return;
			// The answer to this text is not in yet: the rows on screen are the pages and the last
			// answer's; open the best row once it is.
			if (!settled) {
				enterFor = q;
				return;
			}
			const row = rows[active];
			if (row) go(row);
		}
	}

	// Ctrl K / Cmd K from the page; the shell's Find buttons send `FIND_EVENT`.
	function onWindowKey(e: KeyboardEvent) {
		if (e.defaultPrevented || !findKey(e)) return;
		// Not twice, and not over a walk-through or an open dialog, menu or list (as Ask's key).
		if (open || keyStandsBack()) return;
		e.preventDefault();
		show();
	}

	$effect(() => {
		const onFind = () => {
			if (!open) show();
		};
		window.addEventListener(FIND_EVENT, onFind);
		return () => {
			window.removeEventListener(FIND_EVENT, onFind);
			search.stop();
		};
	});
</script>

<svelte:window onkeydown={onWindowKey} />

<Dialog
	bind:open
	title="Find"
	class="find-box"
	initialFocus={() => input}
	onOpenChange={(o) => {
		if (!o) close();
	}}
>
	<button type="button" class="btn icon close" onclick={close} aria-label="Close" data-testid="find-close">
		<Icon path={CLOSE} size={18} />
	</button>
	<div class="field">
		<span class="lens"><Icon path={SEARCH} size={18} /></span>
		<input
			bind:this={input}
			bind:value={text}
			oninput={typed}
			{onkeydown}
			class="input"
			type="text"
			role="combobox"
			aria-label="Find"
			aria-expanded={rows.length > 0}
			aria-controls={listId}
			aria-autocomplete="list"
			aria-activedescendant={active >= 0 && rows[active] ? optionId(active) : undefined}
			placeholder="Find a project, company, person or page"
			maxlength={FIND_MAX}
			autocomplete="off"
			autocapitalize="off"
			spellcheck="false"
			enterkeyhint="go"
			data-testid="find-field"
		/>
	</div>

	<p class="sr-only" role="status" data-testid="find-count">{said}</p>

	<div class="results" bind:this={list}>
		<div role="listbox" id={listId} aria-label="Results" aria-busy={asking && !settled} class:empty={rows.length === 0}>
			{#each sections as s, g (s.heading)}
				<div role="group" aria-labelledby="{uid}-g{g}" class="group">
					<div role="presentation" id="{uid}-g{g}" class="heading">{s.heading}</div>
					{#each s.rows as { row, i } (`${row.kind}:${row.id}`)}
						<a
							role="option"
							id={optionId(i)}
							href={hrefOf(row)}
							tabindex="-1"
							aria-selected={i === active}
							class="row"
							data-testid="find-row"
							onclick={(e) => {
								if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
								close();
							}}
							onmousemove={() => {
								if (active !== i) {
									active = i;
									moved = true;
								}
							}}
						>
							<span class="icon"><Icon path={navIcon(row.icon)} size={18} /></span>
							<span class="text">
								<span class="name">{row.name}</span>
								{#if row.detail}<span class="detail">{row.detail}</span>{/if}
							</span>
						</a>
					{/each}
				</div>
			{/each}
		</div>
		{#if failed}
			<p class="line" data-testid="find-failed">Find is not answering. Try again.</p>
		{:else if nothing}
			<p class="line" data-testid="find-nothing">Nothing matches “{q}”.</p>
		{/if}
	</div>
	<!-- The keys, said quietly under the list (a laptop; a phone has no keys to press). -->
	<p class="keys" aria-hidden="true" data-testid="find-keys">Up and down to move, Enter to open, Esc to close</p>
</Dialog>

<style>
	/* The box: the field stays at the top, the results scroll under it. Wider than a form dialog,
	   so a name and what it is fit on one line. */
	:global(.ui-dialog.find-box) {
		--ui-dialog-width: 600px;
		display: flex;
		flex-direction: column;
		padding: var(--space-4);
	}
	/* The title names the dialog for a screen reader; the field says what it is for, so no
	   heading is drawn above it. */
	:global(.ui-dialog.find-box .ui-dialog__title) {
		position: absolute;
		width: 1px;
		height: 1px;
		margin: -1px;
		padding: 0;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	/* A small X at the field's end (a 44 px target), not a second row of chrome. */
	.close {
		position: absolute;
		top: var(--space-4);
		right: var(--space-4);
		z-index: 1;
	}
	.field {
		position: relative;
		flex: none;
		margin-right: calc(var(--hit) + var(--space-2));
	}
	.keys {
		flex: none;
		margin: var(--space-2) 0 0;
		color: var(--text-2);
		font: var(--t-tiny);
	}
	@media (pointer: coarse) {
		.keys {
			display: none;
		}
	}
	.lens {
		position: absolute;
		left: var(--space-3);
		top: 50%;
		transform: translateY(-50%);
		display: inline-flex;
		color: var(--text-2);
		pointer-events: none;
	}
	.field .input {
		width: 100%;
		padding-left: calc(var(--space-3) + 18px + var(--space-2));
	}
	.results {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		margin: var(--space-2) calc(-1 * var(--space-2)) 0;
		padding: 0 var(--space-2);
		overscroll-behavior: contain;
	}
	[role='listbox'].empty {
		display: none;
	}
	.group + .group {
		margin-top: var(--space-2);
	}
	.heading {
		padding: var(--space-2) var(--space-2) var(--space-1);
		color: var(--text-2);
		font: var(--t-label);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: var(--space-2);
		border-radius: var(--radius-input);
		color: var(--text);
		text-decoration: none;
	}
	/* The active row: a step lighter and a bar at its start (not colour alone). */
	.row[aria-selected='true'] {
		background: var(--surface-3);
		color: var(--text-strong);
		box-shadow: inset 3px 0 0 var(--text-strong);
	}
	.icon {
		display: inline-flex;
		flex: none;
		color: var(--text-2);
	}
	.text {
		display: flex;
		align-items: baseline;
		gap: var(--space-3);
		flex: 1 1 auto;
		min-width: 0;
	}
	.name {
		flex: 0 1 auto;
		min-width: 0;
		color: var(--text-strong);
		font: var(--t-strong);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.detail {
		flex: 1 1 auto;
		min-width: 0;
		color: var(--text-2);
		font: var(--t-label);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.line {
		margin: var(--space-3) var(--space-2);
		color: var(--text-2);
	}

	/* A phone: a sheet the full height of the window (as More), so the field stays at the top
	   while the results come; it ends above the call strip and the on-screen keyboard. */
	@media (max-width: 767px) {
		:global(.ui-dialog.find-box) {
			inset: var(--banner) 0 calc(var(--call-space) + var(--keyboard-cover, 0px));
			width: 100%;
			height: auto;
			max-height: none;
			margin: 0;
			border-radius: 0;
			padding: var(--space-4) var(--space-3) calc(var(--space-4) + env(safe-area-inset-bottom));
		}
		:global(.ui-overlay.find-box) {
			top: var(--banner);
		}
		.close {
			top: var(--space-3);
			right: var(--space-3);
		}
		.keys {
			display: none;
		}
		/* The name, and under it what it is. */
		.text {
			flex-direction: column;
			align-items: stretch;
			gap: 0;
		}
	}
</style>
