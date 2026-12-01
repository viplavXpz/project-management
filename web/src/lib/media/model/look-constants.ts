/**
 * The 3D look's names and limits (D36), free of three.js so pages and the viewer's toolbar can
 * import them without pulling the 3D chunk. `looks.ts` builds the environments.
 */
export type Lighting = 'studio' | 'softbox' | 'daylight';
export const LIGHTINGS: readonly Lighting[] = ['studio', 'softbox', 'daylight'];
export const LIGHTING_LABEL: Record<Lighting, string> = {
	studio: 'Studio',
	softbox: 'Softbox',
	daylight: 'Daylight'
};
export const MIN_EXPOSURE = 0.25;
export const MAX_EXPOSURE = 4;

/** `v` limited to the allowed exposure range (NaN is the neutral 1). */
export function clampExposure(v: number): number {
	if (!Number.isFinite(v)) return 1;
	return Math.min(MAX_EXPOSURE, Math.max(MIN_EXPOSURE, v));
}
