<script lang="ts">
	/**
	 * Add a company: its name, and (if known) its website and where it is. A company you already
	 * have is named with a link; one that is with another rep gets the plain "already with the
	 * sales team" sentence. Opens the new company's page on success.
	 */
	import { sendJson } from '$lib/api/client';
	import { PEOPLE_MESSAGES } from '$lib/sales/people/messages';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';

	let { open = $bindable(false), onsaved }: {
		open?: boolean;
		onsaved: (id: string) => void;
	} = $props();

	let name = $state('');
	let website = $state('');
	let location = $state('');
	let error = $state('');
	let existing = $state<string | null>(null);
	/** A company with a near name (case, punctuation, Ltd/Pvt/Inc left out): offered before adding. */
	let similar = $state<{ id: string; name: string } | null>(null);
	let busy = $state(false);

	$effect(() => {
		if (!open) {
			name = website = location = error = '';
			existing = null;
			similar = null;
		}
	});

	const MESSAGES: Record<string, string> = {
		...PEOPLE_MESSAGES,
		duplicate: 'You already have a company with this name.',
		invalid_website: 'That website does not look right. Check it, or leave it empty.',
		invalid_location: 'That place is too long. Shorten it, or leave it empty.'
	};

	async function save(e: SubmitEvent | null, addAnyway = false) {
		e?.preventDefault();
		if (busy) return;
		error = '';
		existing = null;
		similar = null;
		if (!name.trim()) {
			error = MESSAGES.invalid_name;
			return;
		}
		busy = true;
		try {
			const body: Record<string, unknown> = { name: name.trim() };
			if (addAnyway) body.add_anyway = true;
			if (website.trim()) body.website = website.trim();
			if (location.trim()) body.location = location.trim();
			const res = await sendJson(fetch, 'POST', '/api/sales/companies', body);
			const data = (await res.json().catch(() => ({}))) as { id?: string; name?: string; code?: string; error?: string };
			if (res.ok && data.id) {
				open = false;
				onsaved(data.id);
				return;
			}
			const code = data.code ?? data.error ?? '';
			if (code === 'similar' && data.id && data.name) {
				similar = { id: data.id, name: data.name };
				return;
			}
			if (code === 'duplicate' && data.id) existing = data.id;
			error = MESSAGES[code] ?? 'This could not be saved. Try again.';
		} catch {
			error = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Add a company" dismissible={!busy}>
	<form class="form" onsubmit={save}>
		<label>Company name<input class="input" bind:value={name} maxlength="200" autocomplete="off" data-testid="new-company-name" /></label>
		<label>Website (if you know it)<input class="input" bind:value={website} autocomplete="off" /></label>
		<label>Where it is (if you know it)<input class="input" bind:value={location} autocomplete="off" /></label>
		{#if error}<FormMessage message={error} />{/if}
		{#if similar}
			<div class="similar" role="status" data-testid="similar-company">
				<p>Looks like <strong>{similar.name}</strong>. Use that?</p>
				<div class="actions">
					<button type="button" class="btn" onclick={() => { const id = similar!.id; open = false; onsaved(id); }} data-testid="use-similar-company">Use {similar.name}</button>
					<button type="button" class="btn quiet" onclick={() => save(null, true)} aria-disabled={busy} data-testid="add-anyway">Add anyway</button>
				</div>
			</div>
		{/if}
		{#if existing}<p><a href="/companies/{existing}" data-testid="open-existing-company">Open this company</a></p>{/if}
		<div class="actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy} data-testid="new-company-save">Add company</button>
		</div>
	</form>
</Dialog>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
	}
	label {
		display: grid;
		gap: var(--space-1);
		font: var(--t-label);
		color: var(--text-strong);
	}
	.similar p {
		margin: 0 0 var(--space-2);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
