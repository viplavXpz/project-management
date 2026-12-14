/** The bulk bar's button for a field, in the words of what it does. Pure. */
export function bulkWords(f: { label: string; actionLabel?: string }): string {
	return f.actionLabel ?? `Change ${f.label.toLowerCase()}`;
}
