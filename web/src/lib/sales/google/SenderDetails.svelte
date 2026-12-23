<script lang="ts">
	/**
	 * Settings > You > Email and calendar: the signed-in person's own job title and phone for their
	 * emails (`{{rep_job_title}}`, `{{rep_phone}}`). Both are optional; a template that uses one
	 * with no fallback cannot be sent until it is filled in. Each person edits only their own.
	 */
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';

	type Profile = { job_title: string | null; phone: string | null };

	let jobTitle = $state('');
	let phone = $state('');
	/** What the server has now: Save is for a change from it. */
	let saved = $state<Profile>({ job_title: null, phone: null });
	/** The details were read: the form shows only then, so a failed load never saves over them. */
	let loaded = $state(false);
	let message = $state('');
	let attempt = $state(0);
	let errors = $state<{ job_title?: string; phone?: string }>({});
	const mutator = createMutator();

	const dirty = $derived(jobTitle.trim() !== (saved.job_title ?? '') || phone.trim() !== (saved.phone ?? ''));

	function show(p: Profile) {
		saved = p;
		jobTitle = p.job_title ?? '';
		phone = p.phone ?? '';
	}

	onMount(async () => {
		try {
			const res = await api(fetch, '/api/sales/email/profile');
			if (res.ok) {
				show((await res.json()) as Profile);
				loaded = true;
			} else message = 'Your details could not be loaded. Reload the page to try again.';
		} catch {
			message = 'Your details could not be loaded. Check your connection and reload the page.';
		}
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		errors = {};
		const result = await mutator.run<Profile>(
			() => sendJson(fetch, 'PUT', '/api/sales/email/profile', { job_title: jobTitle.trim() || null, phone: phone.trim() || null }),
			{
				done: 'Your email details are saved',
				invalidate: false,
				messages: {
					invalid_job_title: 'Use one line of up to 100 characters.',
					invalid_phone: 'That is not a valid phone number. Include the country code, like +91 98765 43210.'
				},
				onOk: (p) => {
					if (p) show(p);
				}
			}
		);
		if (result.status === 'error') {
			if (result.code === 'invalid_job_title') errors = { job_title: result.message };
			else if (result.code === 'invalid_phone') errors = { phone: result.message };
			else message = messageOf(result);
			attempt += 1;
		}
	}
</script>

<section class="details" aria-labelledby="sender-h" data-testid="sender-details">
	<h2 id="sender-h">Your details in emails</h2>
	<p class="lead">Your name and email go into your letters on their own. Add your job title and phone so a template can use them. Both are optional.</p>
	{#if !loaded}
		<FormMessage {message} {attempt} />
	{:else}
		<form class="ui-form" onsubmit={save} novalidate>
			<FormMessage {message} {attempt} />
			<Field label="Job title" optional error={errors.job_title}>
				{#snippet children(a)}<input class="input" type="text" maxlength="100" bind:value={jobTitle} {...a.input} data-testid="sender-job-title" />{/snippet}
			</Field>
			<Field label="Phone" optional hint="Include the country code, like +91 98765 43210." error={errors.phone}>
				{#snippet children(a)}<input class="input" type="tel" autocomplete="tel" bind:value={phone} {...a.input} data-testid="sender-phone" />{/snippet}
			</Field>
			<div class="actions">
				<button type="submit" class="btn" disabled={!dirty} aria-disabled={mutator.busy ? 'true' : undefined} data-testid="sender-save">Save</button>
			</div>
		</form>
	{/if}
</section>

<style>
	.details h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.lead {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	/* Under the fields, at their left edge (UI audit 23 Dec: the form's usual end-of-form place
	   floated it between the 360 px fields and the box's edge). */
	.details .actions {
		display: flex;
		justify-content: flex-start;
		justify-self: start;
	}
</style>
