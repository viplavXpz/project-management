/**
 * The 3D lighting presets (D36), all generated in code (no downloaded HDRIs), so the studio's
 * choice looks the same for every viewer and in the render service:
 *
 * - `studio`: three.js's `RoomEnvironment` (the Plan 3 default);
 * - `softbox`: a dark room lit by large rectangular light boxes (key, fill, rim);
 * - `daylight`: a procedural sky (zenith blue, white horizon, warm ground) with a sun.
 *
 * Each is turned into a PMREM environment map. Exposure is not part of the environment: it is
 * the renderer's `toneMappingExposure` (0.25 to 4).
 */
import {
	BackSide,
	BoxGeometry,
	Color,
	Mesh,
	MeshBasicMaterial,
	PMREMGenerator,
	Scene,
	ShaderMaterial,
	SphereGeometry,
	type Texture,
	type WebGLRenderer
} from 'three';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';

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

function light(scene: Scene, size: [number, number, number], at: [number, number, number], strength: number) {
	const m = new Mesh(new BoxGeometry(...size), new MeshBasicMaterial({ color: new Color().setScalar(strength) }));
	m.position.set(...at);
	scene.add(m);
}

function softboxScene(): Scene {
	const s = new Scene();
	s.background = new Color(0x050505);
	light(s, [6, 0.2, 6], [0, 5, 0], 9); // key: overhead
	light(s, [0.2, 4, 5], [-5, 1.5, 1], 4); // fill: left
	light(s, [0.2, 3, 3], [5, 1.5, -2], 6); // rim: right and behind
	light(s, [5, 0.2, 0.2], [0, 0.4, 5], 1.5); // a strip in front, for highlights
	return s;
}

function daylightScene(): Scene {
	const s = new Scene();
	const sky = new Mesh(
		new SphereGeometry(50, 32, 16),
		new ShaderMaterial({
			side: BackSide,
			depthWrite: false,
			uniforms: {},
			vertexShader: 'varying vec3 vP; void main(){ vP = normalize(position); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }',
			fragmentShader:
				'varying vec3 vP; void main(){ float h = vP.y; vec3 zenith = vec3(0.18, 0.42, 0.95); vec3 horizon = vec3(1.0, 1.0, 1.0); vec3 ground = vec3(0.32, 0.28, 0.24); vec3 c = h > 0.0 ? mix(horizon, zenith, pow(h, 0.55)) : mix(horizon, ground, pow(-h, 0.4)); gl_FragColor = vec4(c * 1.4, 1.0); }'
		})
	);
	s.add(sky);
	const sun = new Mesh(new SphereGeometry(4, 16, 8), new MeshBasicMaterial({ color: new Color().setScalar(40) }));
	sun.position.set(20, 30, 14);
	s.add(sun);
	return s;
}

/** An environment map for `lighting`; free it with `texture.dispose()`. */
export function buildEnvironment(renderer: WebGLRenderer, lighting: Lighting): Texture {
	const pmrem = new PMREMGenerator(renderer);
	try {
		if (lighting === 'studio') {
			const room = new RoomEnvironment();
			const t = pmrem.fromScene(room, 0.04).texture;
			room.dispose?.();
			return t;
		}
		const scene = lighting === 'softbox' ? softboxScene() : daylightScene();
		const t = pmrem.fromScene(scene, 0.02).texture;
		scene.traverse((o) => {
			const mesh = o as Mesh;
			mesh.geometry?.dispose();
			(mesh.material as { dispose?: () => void } | undefined)?.dispose?.();
		});
		return t;
	} finally {
		pmrem.dispose();
	}
}
