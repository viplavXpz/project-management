<!--
	The people at the client the project invites: a name and an email each (they sign in with it),
	and a WhatsApp number if given, which gets a copy. A row left empty is not sent. Nothing reaches
	them until the plan is sent.
-->
<script lang="ts">
	import HelperMark from './HelperMark.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE, PLUS } from '$lib/ui/icons';
	import { issueText, type DraftClientPerson } from './draft';
	import type { DraftEditor } from './editor.svelte';

	/** The most a draft invites (the server's limit). */
	const MAX = 10;

	let { editor, tried }: { editor: DraftEditor; tried: boolean } = $props();

	const rows = $derived<DraftClientPerson[]>(editor.draft.client_people ?? []);
	/** The rows whose fields were left once: their problems show from then on. */
	let seen = $state<Record<number, boolean>>({});
	// Another draft loaded: nothing of the last one was left yet.
	$effect(() => {
		void editor.loads;
		seen = {};
	});

	function set(i: number, part: Partial<DraftClientPerson>) {
		const next = rows.map((r, k) => (k === i ? { ...r, ...part } : r));
		editor.change({ ...editor.draft, client_people: next }, { typing: true });
	}
	function add() {
		editor.change({ ...editor.draft, client_people: [...rows, { name: '', contact: '' }] }, { typing: true });
	}
	function remove(i: number) {
		const next = rows.filter((_, k) => k !== i);
		const moved: Record<number, boolean> = {};
		for (const [k, v] of Object.entries(seen)) {
			const n = Number(k);
			if (n < i) moved[n] = v;
			else if (n > i) moved[n - 1] = v;
		}
		seen = moved;
		editor.change({ ...editor.draft, client_people: next });
	}
	const problems = (i: number, part: 'name' | 'contact' | 'phone') =>
		editor
			.issuesAt(`client_people[${i}]`)
			.filter((x) => x.blocking && (x.field.endsWith(`.${part}`) || (part === 'contact' && x.field === `client_people[${i}]`)))
			.map((x) => issueText(x));
	const reach = (r: DraftClientPerson) =>
		!r.contact.trim() ? '' : r.phone?.trim() ? 'Emailed, and sent on WhatsApp, when you send the plan.' : 'Emailed when you send the plan.';
	const touched = (r: DraftClientPerson) => r.name.trim() !== '' || r.contact.trim() !== '' || (r.phone ?? '').trim() !== '';
</script>

{#if rows.length > 0}
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" aria-label="People at the client" data-testid="client-people">
		{#each rows as r, i (i)}
			{@const show = tried || seen[i]}
			{@const nameErr = show ? problems(i, 'name')[0] : ''}
			{@const contactErr = show ? problems(i, 'contact')[0] : ''}
			{@const phoneErr = show ? problems(i, 'phone')[0] : ''}
			<li data-testid="client-person">
				<div class="fld">
					<label for="cp-name-{i}">Name<HelperMark {editor} field="client_people[{i}]" /></label>
					<input
						id="cp-name-{i}"
						aria-label="Person {i + 1} name"
						class="input"
						type="text"
						maxlength="200"
						autocomplete="off"
						value={r.name}
						aria-invalid={nameErr ? 'true' : undefined}
						aria-describedby={nameErr ? `cp-name-${i}-e` : undefined}
						oninput={(e) => set(i, { name: e.currentTarget.value })}
						onblur={() => (seen = { ...seen, [i]: touched(r) })}
					/>
					{#if nameErr}<p id="cp-name-{i}-e" class="err" role="alert">{nameErr}</p>{/if}
				</div>
				<div class="fld">
					<label for="cp-contact-{i}">Email</label>
					<input
						id="cp-contact-{i}"
						aria-label="Person {i + 1} email"
						class="input"
						type="text"
						inputmode="email"
						autocomplete="off"
						autocapitalize="off"
						spellcheck="false"
						value={r.contact}
						aria-invalid={contactErr ? 'true' : undefined}
						aria-describedby="cp-contact-{i}-n"
						oninput={(e) => set(i, { contact: e.currentTarget.value })}
						onblur={() => (seen = { ...seen, [i]: touched(r) })}
					/>
					<p id="cp-contact-{i}-n" class:err={!!contactErr} role={contactErr ? 'alert' : undefined}>
						{contactErr || reach(r) || 'They sign in with it.'}
					</p>
				</div>
				<div class="fld">
					<label for="cp-phone-{i}">WhatsApp number <span class="opt">(optional)</span></label>
					<input
						id="cp-phone-{i}"
						aria-label="Person {i + 1} WhatsApp number"
						class="input"
						type="text"
						inputmode="tel"
						autocomplete="off"
						spellcheck="false"
						value={r.phone ?? ''}
						aria-invalid={phoneErr ? 'true' : undefined}
						aria-describedby={phoneErr ? `cp-phone-${i}-e` : undefined}
						oninput={(e) => set(i, { phone: e.currentTarget.value })}
						onblur={() => (seen = { ...seen, [i]: touched(r) })}
					/>
					{#if phoneErr}<p id="cp-phone-{i}-e" class="err" role="alert">{phoneErr}</p>{/if}
				</div>
				<button type="button" class="btn icon" aria-label="Remove {r.name.trim() || `person ${i + 1}`}" onclick={() => remove(i)}><Icon path={CLOSE} /></button>
			</li>
		{/each}
	</ul>
{/if}
{#if rows.length < MAX}
	<div><button type="button" class="btn quiet small" onclick={add}><Icon path={PLUS} size={18} />Add a person</button></div>
{/if}

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1fr) var(--hit-icon);
		gap: var(--space-3);
		align-items: start;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	li > button {
		margin-top: calc(var(--space-1) + 18px);
	}
	.fld {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
	}
	label,
	p {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	p {
		font-weight: 400;
	}
	.err {
		color: var(--danger);
	}
	.opt {
		font-weight: 400;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr) var(--hit-icon);
		}
		.fld {
			grid-column: 1;
		}
		li > button {
			grid-column: 2;
			grid-row: 1;
		}
	}
</style>
