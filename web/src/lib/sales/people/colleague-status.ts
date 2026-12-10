/** The status words of a colleague row: the name the server sent, else the studio's list, else nothing
 *  (never the raw key). */
export function colleagueStatus(
	p: { status: string; status_label?: string | null },
	labels: Map<string, string>
): string {
	return p.status_label?.trim() || labels.get(p.status) || '';
}
