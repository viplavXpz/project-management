<script lang="ts">
	/**
	 * Add a company (refreshed 17 Dec, the Add lead build): its name, and if known its website and
	 * where it is; under More details its country and industry (segment). A company you already
	 * have is named with a link under the name; one that is with another rep gets the plain
	 * "already with the sales team" sentence. A near name ("Nord Home Pvt Ltd" beside "Nord Home")
	 * is asked about under the name, with a quiet "Use Nord Home": the dialog keeps one filled
	 * button. Opens the new company's page on success.
	 *
	 * `client`: the same dialog for Settings › Client companies (one company record, one Add
	 * company): it makes a client through `POST /api/companies`, which has no near-name check and
	 * no sales part (no industry), and keeps company names to 120 characters.
	 */
	import { sendJson } from '$lib/api/client';
	import { COMPANY_MESSAGES } from '$lib/admin/errors';
	import { PEOPLE_MESSAGES } from '$lib/sales/people/messages';
	import { countryOptions } from '$lib/sales/people/local-time';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { askToClose } from '$lib/ui/unsaved.svelte';

	let { open = $bindable(false), client = false, onsaved }: {
		open?: boolean;
		/** Make a client (Settings › Client companies) instead of a sales prospect. */
		client?: boolean;
		/** The new company's id and name. */
		onsaved: (id: string, name: string) => void;
	} = $props();

	type FieldKey = 'name' | 'website' | 'location' | 'country' | 'segment';

	let name = $state('');
	let website = $state('');
	let location = $state('');
	let country = $state('');
	let segment = $state('');
	let more = $state(false);
	let error = $state('');
	let errors = $state<Partial<Record<FieldKey, string>>>({});
	let existing = $state<string | null>(null);
	/** A company with a near name (case, punctuation, Ltd/Pvt/Inc left out): offered before adding. */
	let similar = $state<{ id: string; name: string } | null>(null);
	let busy = $state(false);

	const countries = $derived([{ value: '', label: 'Not known' }, ...countryOptions(country)]);
	const typed = $derived(!busy && ([name, website, location, segment].some((v) => v.trim() !== '') || country !== ''));

	$effect(() => {
		if (!open) {
			name = website = location = country = segment = error = '';
			errors = {};
			more = false;
			existing = null;
			similar = null;
		}
	});

	const MESSAGES: Record<string, string> = $derived({
		...PEOPLE_MESSAGES,
		...(client ? { ...COMPANY_MESSAGES, invalid_country: PEOPLE_MESSAGES.invalid_country } : {}),
		duplicate: 'You already have a company with this name.',
		invalid_website: 'That website does not look right. Check it, or leave it empty.',
		invalid_location: 'That place is too long. Shorten it, or leave it empty.',
		invalid_segment: 'That industry is too long. Shorten it, or leave it empty.'
	});

	function fieldOf(code: string): FieldKey | null {
		if (code === 'invalid_name' || code === 'duplicate' || code === 'with_sales_team' || code === 'name_taken') return 'name';
		if (code === 'invalid_website') return 'website';
		if (code === 'invalid_location') return 'location';
		if (code === 'invalid_country') return 'country';
		if (code === 'invalid_segment') return 'segment';
		return null;
	}

	async function cancel() {
		if (!typed || (await askToClose())) open = false;
	}

	function useSimilar() {
		if (!similar) return;
		const { id, name: chosen } = similar;
		open = false;
		onsaved(id, chosen);
	}

	async function save(e: SubmitEvent | null, addAnyway = false) {
		e?.preventDefault();
		if (busy) return;
		error = '';
		errors = {};
		existing = null;
		if (!name.trim()) {
			errors = { name: MESSAGES.invalid_name };
			return;
		}
		const anyway = addAnyway;
		similar = null;
		busy = true;
		try {
			const body: Record<string, unknown> = { name: name.trim() };
			if (anyway) body.add_anyway = true;
			if (website.trim()) body.website = website.trim();
			if (location.trim()) body.location = location.trim();
			if (country) body.country = country;
			if (!client && segment.trim()) body.segment = segment.trim();
			if (client) {
				delete body.add_anyway;
				body.as_client = true;
			}
			const res = await sendJson(fetch, 'POST', client ? '/api/companies' : '/api/sales/companies', body);
			const data = (await res.json().catch(() => ({}))) as { id?: string; name?: string; code?: string; error?: string };
			if (res.ok && data.id) {
				open = false;
				onsaved(data.id, name.trim());
				return;
			}
			const code = data.code ?? data.error ?? '';
			if (code === 'similar' && data.id && data.name) {
				similar = { id: data.id, name: data.name };
				return;
			}
			if (code === 'duplicate' && data.id) existing = data.id;
			const message = MESSAGES[code] ?? 'This could not be saved. Try again.';
			const at = fieldOf(code);
			if (at === 'country' || at === 'segment') more = true;
			if (at) errors = { [at]: message };
			else error = message;
		} catch {
			error = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<Dialog bind:open title="Add a company" dismissible={!busy} dirty={typed}>
	<form class="ui-form" onsubmit={save} aria-busy={busy} novalidate>
		<div class="name">
			<Field label="Company name" width="full" error={errors.name}>
				{#snippet children(a)}<input class="input" bind:value={name} maxlength={client ? 120 : 200} autocomplete="off" {...a.input} data-testid="new-company-name" />{/snippet}
			</Field>
			{#if existing}<a class="open" href="/companies/{existing}" data-testid="open-existing-company">Open this company</a>{/if}
			{#if similar}
				<div class="similar" role="status" data-testid="similar-company">
					<p>Looks like <strong>{similar.name}</strong>. Use that?</p>
					<div class="near-acts">
						<button type="button" class="btn quiet small" onclick={useSimilar} data-testid="use-similar-company">Use {similar.name}</button>
						<button type="button" class="btn text small" onclick={() => save(null, true)} aria-disabled={busy ? 'true' : undefined} data-testid="add-anyway">Add anyway</button>
					</div>
				</div>
			{/if}
		</div>
		<Field label="Website" width="full" optional error={errors.website}>
			{#snippet children(a)}<input class="input" bind:value={website} autocomplete="off" placeholder="nordhome.com" {...a.input} data-testid="new-company-website" />{/snippet}
		</Field>
		<Field label="Where it is" width="full" optional error={errors.location}>
			{#snippet children(a)}<input class="input" bind:value={location} autocomplete="off" placeholder="City, country" {...a.input} data-testid="new-company-location" />{/snippet}
		</Field>
		<details bind:open={more} class="more">
			<summary>More details</summary>
			<div class="more-fields">
				<Field label="Country" optional error={errors.country}>
					{#snippet children(a)}<Select bind:value={country} options={countries} placeholder="Not known" testid="new-company-country" {...a.kit} />{/snippet}
				</Field>
				{#if !client}
					<Field label="Industry (segment)" width="full" optional error={errors.segment}>
						{#snippet children(a)}<input class="input" bind:value={segment} autocomplete="off" placeholder="Home appliances" {...a.input} data-testid="new-company-segment" />{/snippet}
					</Field>
				{/if}
			</div>
		</details>
		<FormMessage message={error} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => void cancel()}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={busy ? 'true' : undefined} data-testid="new-company-save">{busy ? 'Adding…' : 'Add company'}</button>
		</div>
	</form>
</Dialog>

<style>
	.ui-form > :global(.fld + .fld) {
		margin-top: 0;
	}
	.name {
		display: grid;
		gap: var(--space-2);
	}
	.open {
		font: var(--t-label);
		font-weight: 400;
	}
	.similar {
		display: grid;
		gap: var(--space-1);
	}
	.similar p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.similar strong {
		color: var(--text-strong);
	}
	.near-acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.more > summary {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.more-fields {
		display: grid;
		gap: var(--space-4);
		margin-top: var(--space-2);
	}
	.more-fields > :global(.fld + .fld) {
		margin-top: 0;
	}
</style>
