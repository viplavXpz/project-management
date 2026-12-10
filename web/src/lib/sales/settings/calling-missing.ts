/** Settings > Calling when the server is not set up: the names (never values) of what is missing. */
export function missingLine(names: string[] | undefined | null): string {
	return names && names.length ? `Missing on the server: ${names.join(', ')}` : '';
}
