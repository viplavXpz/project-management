<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { safeReturnTo, withFragment } from '$lib/auth/return-to';
	import { NO_CODE_WAIT_TEXT, SIGN_IN_TAB_KEY, googleError, initialTab, isTeamAddress, type SignInTab } from '$lib/auth/sign-in-tab';
	import Field from '$lib/ui/Field.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';

	let { data } = $props();

	let identifier = $state('');
	let busy = $state(false);
	let input: HTMLInputElement | undefined = $state();
	let message = $state('');
	// The button stays disabled until the page is interactive: a native form submit before
	// that would put the person's email or number into the URL.
	let ready = $state(false);
	// What the person has chosen: a click on a tab wins over what the browser remembers.
	let chosen = false;
	let tab = $state<SignInTab>(
		initialTab(null, page.url.searchParams.get('error'))
	);
	function pick(value: SignInTab) {
		chosen = true;
		tab = value;
	}
	// The link's #fragment (#plan, #change-…) never reaches the server: carry it through sign-in.
	let hash = $state('');
	onMount(() => {
		hash = location.hash;
		ready = true;
		if (!chosen) {
			try {
				tab = initialTab(localStorage.getItem(SIGN_IN_TAB_KEY), page.url.searchParams.get('error'));
			} catch {
				// Storage can be blocked in in-app browsers: the client tab stays.
			}
		}
		// Back from the code page ("Use another address"): what was typed is still there.
		try {
			identifier ||= JSON.parse(sessionStorage.getItem('xp_signin') ?? 'null')?.identifier ?? '';
		} catch {
			// Storage can be blocked in in-app browsers.
		}
	});

	const returnTo = $derived(withFragment(safeReturnTo(page.url.searchParams.get('return_to')), hash));
	/** Why the Google sign-in sent the person back here (?error=…), in words. */
	const googleFailed = $derived(googleError(page.url.searchParams.get('error')));
	const teamDomains = $derived(data.options.team_domains);
	/** Only the domain is looked at: the same line for an address that exists and one that does not. */
	const teamAddress = $derived(isTeamAddress(identifier, teamDomains));
	const googleHref = $derived(`/api/auth/google/start?return_to=${encodeURIComponent(returnTo)}`);

	/** Remembers on this browser that its person signs in with Google. */
	function rememberTeam() {
		try {
			localStorage.setItem(SIGN_IN_TAB_KEY, 'team');
		} catch {
			// Storage can be blocked: the next visit opens the client tab.
		}
	}

	/** The channel follows from what was typed, as the server decides it: an @ is an email. */
	const byEmail = (value: string) => value.includes('@');

	/** A plausible email or phone number. Checking the format reveals nothing about accounts. */
	function looksSendable(value: string): boolean {
		if (byEmail(value)) return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value);
		return /^\+?[\d\s()-]{7,20}$/.test(value) && value.replace(/\D/g, '').length >= 7;
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		const value = identifier.trim();
		if (!looksSendable(value)) {
			message = byEmail(value)
				? 'Enter your email address, like name@company.com.'
				: 'Enter your email address, or your WhatsApp number with the country code, like +91 98765 43210.';
			input?.focus();
			return;
		}
		busy = true;
		try {
			const res = await postJson(fetch, '/api/auth/code/request', {
				identifier: value
			});
			if (res.status === 202) {
				const { challenge_id } = await res.json();
				try {
					sessionStorage.setItem('xp_signin', JSON.stringify({ identifier: value, at: Date.now() }));
				} catch {
					// Storage can be blocked in in-app browsers: only "resend" is affected.
				}
				await goto(
					`/sign-in/code?challenge=${encodeURIComponent(challenge_id)}&return_to=${encodeURIComponent(returnTo)}`
				);
			} else if (res.status === 400) {
				message = 'Enter an email address or WhatsApp number we can send a code to.';
			} else {
				message = 'Something went wrong. Please try again in a moment.';
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Sign in · Xperienz</title>
</svelte:head>

<div class="segments">
<Tabs
	bind:value={tab}
	onValueChange={() => (chosen = true)}
	label="Sign in as"
	tabs={[
		{ value: 'client', label: 'Client or partner' },
		{ value: 'team', label: 'Xperienz team' }
	]}
>
	{#snippet panel(which)}
		{#if which === 'client'}
			<h1>Welcome</h1>
			<form onsubmit={submit} novalidate>
				<Field label="Email or WhatsApp number" width="full" error={message || null} hint="We will send a 6-digit code to this email or WhatsApp number.">
					{#snippet children(a)}
						<input
							class="input"
							type="text"
							name="identifier"
							autocomplete="username"
							placeholder="name@brand.com or +91 …"
							autocapitalize="off"
							spellcheck="false"
							required
							{...a.input}
							bind:this={input}
							bind:value={identifier}
							oninput={() => (message = '')}
						/>
					{/snippet}
				</Field>
				{#if teamAddress}
					<div class="team-note" role="status">
						<p>This is a team address. Team members sign in with Google.</p>
						<!-- A team address: the team sign-in is the main button and the code the quiet one (UI audit 24 Dec, no. 29). -->
						<button type="button" class="btn" onclick={() => pick('team')} data-testid="use-team-sign-in">Use the team sign-in</button>
					</div>
				{/if}
				<button class="btn" class:quiet={teamAddress} type="submit" disabled={!ready} aria-disabled={busy ? 'true' : undefined}>{busy ? 'Sending' : 'Send me a code'}</button>
			</form>
			<!-- Nobody who gets no code is left without a next step (review 1, no. 3). -->
			<p class="help" data-testid="signin-help">{NO_CODE_WAIT_TEXT} Then ask your contact at the studio to send your invitation again.</p>
		{:else}
			<h1>Welcome</h1>
			<p class="sub">
				Sign in with your company Google account{#if teamDomains.length}{' '}(@{teamDomains[0]}){/if}.
			</p>
			{#if googleFailed}
				<!-- A box with a mark, right above the button: not thin red text that reads as a heading. -->
				<div class="notice" role="alert">
					<span class="mark" aria-hidden="true">!</span>
					<div>
						<p class="error-text" data-testid="google-error">{googleFailed}</p>
						<p class="more">Still stuck? Ask a studio admin to check your access.</p>
					</div>
				</div>
			{/if}
			<a class="google-btn" href={googleHref} onclick={rememberTeam}>
				<svg class="g" viewBox="0 0 48 48" aria-hidden="true" focusable="false"><path fill="#EA4335" d="M24 9.5c3.5 0 6.6 1.2 9.1 3.6l6.8-6.8C35.8 2.4 30.3 0 24 0 14.6 0 6.6 5.4 2.6 13.2l7.9 6.2C12.4 13.7 17.7 9.5 24 9.5z"/><path fill="#4285F4" d="M46.5 24.5c0-1.6-.1-3.1-.4-4.5H24v9h12.7c-.6 3-2.3 5.5-4.8 7.2l7.7 6c4.5-4.2 6.9-10.3 6.9-17.7z"/><path fill="#FBBC05" d="M10.5 28.6c-.5-1.4-.8-3-.8-4.6s.3-3.2.8-4.6l-7.9-6.2C.9 16.5 0 20.1 0 24s.9 7.5 2.6 10.8l7.9-6.2z"/><path fill="#34A853" d="M24 48c6.5 0 11.9-2.1 15.9-5.8l-7.7-6c-2.2 1.5-5 2.3-8.2 2.3-6.3 0-11.6-4.2-13.5-10l-7.9 6.2C6.6 42.6 14.6 48 24 48z"/></svg>
				<span>Sign in with Google</span>
			</a>
		{/if}
	{/snippet}
</Tabs>
</div>

<style>
	h1 {
		margin: 0 0 var(--space-4);
	}
	form {
		display: grid;
		gap: var(--space-1);
	}
	.btn {
		margin-top: var(--space-3);
	}
	.team-note {
		display: grid;
		justify-items: start;
		gap: var(--space-2);
		margin-top: var(--space-2);
		padding: var(--space-3);
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.team-note p {
		margin: 0;
		color: var(--text-strong);
	}
	.team-note .btn {
		margin-top: 0;
	}
	.sub,
	.hint {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.hint {
		margin: var(--space-2) 0 0;
		font: var(--t-label);
	}
	.help {
		margin: var(--space-4) 0 0;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.notice {
		display: flex;
		gap: var(--space-3);
		margin: 0 0 var(--space-3);
		padding: var(--space-3);
		background: var(--surface-1);
		border: 1px solid var(--danger);
		border-radius: var(--radius-card);
	}
	.notice .mark {
		display: grid;
		place-items: center;
		flex: none;
		width: 22px;
		height: 22px;
		border-radius: 50%;
		background: var(--danger);
		color: var(--bg);
		font: var(--t-strong);
		font-size: 14px;
		line-height: 1;
	}
	.notice p {
		margin: 0;
	}
	.notice .more {
		margin-top: var(--space-1);
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	/* The one white button: Google's own look, on the dark page. */
	.google-btn {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-4);
		border-radius: var(--radius-input);
		background: var(--text-strong);
		color: var(--bg);
		font-weight: 600;
		text-decoration: none;
	}
	.google-btn:hover {
		background: var(--text);
	}
	.g {
		width: 18px;
		height: 18px;
		flex: none;
	}
	/* The two tabs fill the row, as segments. */
	.segments :global(.ui-tabs__list) {
		width: 100%;
	}
	.segments :global(.ui-tabs__tab) {
		flex: 1 1 0;
		padding: var(--space-1) var(--space-2);
		/* A label may take two lines on a narrow phone. */
		white-space: normal;
		text-align: center;
	}
</style>
