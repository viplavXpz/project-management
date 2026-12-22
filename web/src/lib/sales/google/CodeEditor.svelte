<script lang="ts">
	/**
	 * A template's text with its codes shown as chips ("First name") instead of braces (UI review
	 * 2.3); one editor for email, brochure and WhatsApp templates. `value` stays in the stored form
	 * (`{{first_name|there}}`, template-codes.ts); old `{first_name}` is read and written back the
	 * new way. A chip is one piece: Backspace removes it whole. Pasted text is plain, and codes in
	 * it become chips. `insert(code)` puts a chip where the caret was last.
	 *
	 * ```svelte
	 * <Field label="Message">{#snippet children(a)}<CodeEditor bind:this={ed} bind:value={t.body} label="Message" {...a.input} />{/snippet}</Field>
	 * <button onclick={() => ed.insert('{{first_name|there}}')}>First name</button>
	 * ```
	 *
	 * Made with `contenteditable` (a textarea cannot hold a chip). The DOM is built here, not by
	 * Svelte, and rebuilt only when `value` changes from outside. It always ends in one `<br>` so
	 * a last empty line shows; that `<br>` is not part of the text.
	 */
	import { CODE_LABEL, EMAIL_CODE_NAMES, codeText, isCode, pieces } from './template-codes';

	let {
		value = $bindable(''),
		label,
		multiline = true,
		rows = 3,
		maxlength,
		id,
		'aria-describedby': describedby,
		'aria-invalid': invalid,
		onfocus,
		testid,
		codes = EMAIL_CODE_NAMES
	}: {
		value?: string;
		/** The field's name for screen readers (a `<label for>` cannot name a contenteditable). */
		label: string;
		/** False: one line (a subject); Enter does nothing and pasted lines join. */
		multiline?: boolean;
		/** The height to start at, in lines. */
		rows?: number;
		/** Characters of the stored form; typing past it is stopped. */
		maxlength?: number;
		id?: string;
		'aria-describedby'?: string;
		'aria-invalid'?: 'true';
		onfocus?: () => void;
		testid?: string;
		/** The codes that become chips (email's fifteen by default; WhatsApp passes its three). */
		codes?: readonly string[];
	} = $props();

	let el = $state<HTMLDivElement>();
	/** The text the DOM shows now (null before the first build). */
	let shown: string | null = null;
	/** Where the caret was when the editor last had it. */
	let caret: Range | null = null;

	function chip(code: string, fallback?: string): HTMLSpanElement {
		const s = document.createElement('span');
		s.className = 'code-chip';
		s.contentEditable = 'false';
		s.dataset.code = code;
		if (fallback !== undefined) s.dataset.fallback = fallback;
		s.textContent = isCode(code, codes) ? CODE_LABEL[code] : code;
		if (fallback) s.title = `${s.textContent}, or “${fallback}” when we do not have it`;
		return s;
	}

	/** Nodes for `text`: words as text, known codes as chips. */
	function nodes(text: string): Node[] {
		return pieces(text, codes).map((p) => ('text' in p ? document.createTextNode(p.text) : chip(p.code, p.fallback)));
	}

	function build() {
		if (!el) return;
		el.replaceChildren(...nodes(value), document.createElement('br'));
		shown = value;
	}

	$effect(() => {
		const v = value;
		if (el && v !== shown) build();
	});

	/** The stored form of what the editor shows. */
	function read(node: Node, top: boolean): string {
		let s = '';
		const kids = Array.from(node.childNodes);
		kids.forEach((n, i) => {
			if (n.nodeType === Node.TEXT_NODE) s += n.textContent ?? '';
			else if (n instanceof HTMLElement) {
				if (n.dataset.code) s += codeText(n.dataset.code, n.dataset.fallback);
				else if (n.tagName === 'BR') {
					if (!(top && i === kids.length - 1)) s += '\n';
				} else if (n.tagName === 'DIV' || n.tagName === 'P') {
					// A browser that wraps a new line in a block: the block starts a line.
					if (s && !s.endsWith('\n')) s += '\n';
					s += read(n, false).replace(/\n$/, '');
				} else s += read(n, false);
			}
		});
		return s.replace(/ /g, ' ');
	}

	function changed() {
		if (!el) return;
		// Keep the closing <br> (a browser drops it when everything is deleted).
		if (!(el.lastChild instanceof HTMLBRElement)) el.append(document.createElement('br'));
		let next = read(el, true);
		if (!multiline) next = next.replace(/\n/g, ' ');
		shown = next;
		value = next;
		remember();
	}

	function remember() {
		const sel = window.getSelection();
		if (!el || !sel || sel.rangeCount === 0) return;
		const r = sel.getRangeAt(0);
		if (el.contains(r.startContainer)) caret = r.cloneRange();
	}

	/** Put `list` where the caret is (over a selection), the caret after them. */
	function place(list: Node[]) {
		if (!el || list.length === 0) return;
		if (document.activeElement === el) remember();
		let r = caret && el.contains(caret.startContainer) ? caret : null;
		if (!r) {
			r = document.createRange();
			if (el.lastChild instanceof HTMLBRElement) r.setStartBefore(el.lastChild);
			else r.selectNodeContents(el);
			r.collapse(el.lastChild instanceof HTMLBRElement);
		}
		r.deleteContents();
		const frag = document.createDocumentFragment();
		frag.append(...list);
		const lastNode = list[list.length - 1];
		r.insertNode(frag);
		const after = document.createRange();
		after.setStartAfter(lastNode);
		after.collapse(true);
		el.focus();
		const sel = window.getSelection();
		sel?.removeAllRanges();
		sel?.addRange(after);
		changed();
	}

	/** The text selected in the box (where the person last was in it), codes as stored. */
	export function selected(): string {
		if (!el || !caret || !el.contains(caret.startContainer)) return '';
		return read(caret.cloneContents(), false);
	}

	/** Insert a code (`{{first_name|there}}`) at the caret, as a chip. */
	export function insert(code: string) {
		place(nodes(code));
	}

	function room(adding: string): boolean {
		return maxlength === undefined || value.length + adding.length <= maxlength;
	}

	function onkeydown(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && ['b', 'i', 'u'].includes(e.key.toLowerCase())) {
			e.preventDefault();
			return;
		}
		if (e.key === 'Enter' && !(e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			if (multiline && room('\n')) place([document.createTextNode('\n')]);
		}
	}

	function onbeforeinput(e: InputEvent) {
		// Formatting and dropped HTML stay out; plain typing goes through.
		if (e.inputType.startsWith('format') || e.inputType === 'insertFromDrop') {
			e.preventDefault();
			return;
		}
		if (e.inputType === 'insertText' && e.data && !room(e.data)) e.preventDefault();
	}

	function onpaste(e: ClipboardEvent) {
		e.preventDefault();
		let text = e.clipboardData?.getData('text/plain') ?? '';
		if (!multiline) text = text.replace(/\s*\n\s*/g, ' ');
		if (maxlength !== undefined) text = text.slice(0, Math.max(0, maxlength - value.length));
		place(nodes(text));
	}
</script>

<div
	bind:this={el}
	class="input code-editor"
	class:multi={multiline}
	style:--rows={rows}
	contenteditable="true"
	role="textbox"
	tabindex="0"
	aria-label={label}
	aria-multiline={multiline ? 'true' : 'false'}
	aria-describedby={describedby}
	aria-invalid={invalid}
	spellcheck="true"
	{id}
	data-testid={testid}
	oninput={changed}
	{onkeydown}
	{onbeforeinput}
	{onpaste}
	ondrop={(e) => e.preventDefault()}
	onkeyup={remember}
	onmouseup={remember}
	onblur={remember}
	onfocus={() => onfocus?.()}
></div>

<style>
	.code-editor {
		padding-block: var(--space-2);
		line-height: 1.6;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		cursor: text;
	}
	.code-editor.multi {
		min-height: calc(var(--rows) * 1.6em + 2 * var(--space-2) + 2px);
	}
	.code-editor:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 1px;
	}
	/* Built by hand above, so not scoped by Svelte. */
	.code-editor :global(.code-chip) {
		display: inline-block;
		margin: 0 1px;
		padding: 0 var(--space-2);
		background: var(--surface-3);
		color: var(--text-strong);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-s);
		font: var(--t-label);
		line-height: 1.5;
		white-space: nowrap;
		user-select: all;
		cursor: default;
	}
</style>
