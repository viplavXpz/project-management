<script lang="ts">
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Sharing and QC · Xperienz</title></svelte:head>

<article class="doc" data-testid="help-sharing">
	<PageHeader title="Sharing and QC" parent={{ label: 'Help', href: '/help' }} />
	<p>
		Two choices per project, set by the project's Lead Artist under Settings on the project's page (press Change). On this page, the
		project's Lead Artist is whoever created the project or is its contact; Admins and Lead Artists act as one on every project. An
		artist who creates a project runs it end to end. On a colleague's project, these choices hold for them like for everyone else.
	</p>

	<h2>Who shares with the client</h2>
	<ul>
		<li>
			<strong>The artist.</strong> Artists on the project share the versions they made. The Lead Artist gets a quiet note in the notifications.
			This is the default.
		</li>
		<li><strong>The Lead Artist.</strong> A new version waits on the Lead Artist's home until the Lead Artist shares it. Artists cannot share.</li>
	</ul>
	<p>Final files always stay with the Lead Artist, whatever this says.</p>
	<p>
		Someone asked only to check one draft, or given one comment to answer, can upload and comment on that project, and nothing more.
		The project's Lead shares what they make.
	</p>

	<h2>QC by a colleague</h2>
	<ul>
		<li><strong>Optional.</strong> Anyone who may share can share without QC. This is the default.</li>
		<li>
			<strong>Required.</strong> Sharing waits until a colleague has passed the draft. Only the Lead Artist can share without it, and writes a
			reason that stays in the history.
		</li>
	</ul>
	<p>
		The colleague who checks sees the draft and writes comments that only the studio sees. "Needs work" wants at least one comment. A
		new draft always starts as not checked. Upload the fix to the same item: the comments stay with the file they were written on.
	</p>

	<h2>What happens when you share</h2>
	<ul>
		<li>The client gets the message after a short wait, 5 minutes by default. Until then they see nothing, and "Undo sharing" takes it back.</li>
		<li>After the wait, only the Lead Artist can take a version back.</li>
		<li>
			If the client is still writing feedback on the version they have, an artist is asked to wait or to ask the Lead Artist. The Lead Artist may share
			anyway, which discards their unsent comments.
		</li>
		<li>
			If the share cannot go out, the client sees nothing and the person who pressed it gets a note with the reason. The Lead Artist is told only
			when that person cannot be.
		</li>
	</ul>
</article>

<style>
	/* One article layout (review 3.1, VI-29): the same as "Correcting a recorded decision". */
	.doc {
		max-width: 46rem;
		line-height: 1.55;
	}
	h2 {
		color: var(--text-strong);
		margin-top: var(--space-5, 2rem);
	}
</style>
