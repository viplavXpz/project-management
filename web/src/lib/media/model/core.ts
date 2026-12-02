/**
 * The 3D viewer core (D24): plain three.js with GLTFLoader + KTX2Loader + MeshoptDecoder,
 * OrbitControls, a fixed `RoomEnvironment` light (PMREM) and PBR Neutral tone mapping.
 *
 * It is only ever imported dynamically (by `ModelViewer.svelte`, and by Task 20's poster
 * renderer as a standalone bundle), so three.js stays out of every page's initial JavaScript.
 * The KTX2 transcoder is self-hosted under `/vendor/basis/` (copied by `scripts/copy-vendor.mjs`).
 */
import {
	Box3,
	Group,
	Mesh,
	MeshBasicMaterial,
	MeshStandardMaterial,
	NeutralToneMapping,
	PerspectiveCamera,
	Raycaster,
	SRGBColorSpace,
	Scene,
	Spherical,
	Vector2,
	Vector3,
	WebGLRenderer,
	type Material,
	type Object3D,
	type Texture
} from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { KTX2Loader } from 'three/addons/loaders/KTX2Loader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { useMobileModel } from '../player';
import { findNode, meshPath, resolvePinPosition } from '../../review/pins';
import type { CameraView, LookSetting, PickResult, PinMarker, Vec3 } from '../../review/pins';
import { buildEnvironment, clampExposure, type Lighting } from './looks';

export const TRANSCODER_PATH = '/vendor/basis/';

export interface ViewerOptions {
	/** `glb_web`. */
	src: string;
	/** `glb_mobile`, used on phone-width screens or low-memory devices. */
	mobileSrc?: string | null;
	/** Called once the model is shown. */
	onReady?: () => void;
	/** Override the phone/low-memory choice (the poster renderer always wants `glb_web`). */
	preferMobile?: boolean;
	transcoderPath?: string;
	/** The look to start with (default: shaded, studio lighting, exposure 1). */
	look?: Partial<LookSetting>;
	/** Where the numbered pin badges go (an element over the canvas; clicks reach `onpinselect`). */
	overlay?: HTMLElement;
	onpinselect?: (id: string) => void;
	/** Called after every drawn frame with the camera (the page mirrors it for tests and pins). */
	onview?: (view: CameraView) => void;
	/** The renderer's pixel ratio (default: the device's, at most 2; the render service uses 1). */
	pixelRatio?: number;
}

export interface Viewer {
	/** The URL that was loaded. */
	readonly loadedSrc: string;
	/** Back to the framing the model was first shown with. */
	resetView(): void;
	/** Orbit by angles in radians (left/right, up/down). */
	orbit(azimuth: number, polar: number): void;
	/** Move closer (factor < 1) or further (factor > 1). */
	zoom(factor: number): void;
	/** Match the canvas's current CSS size. */
	resize(): void;
	/** Draw one frame now. */
	render(): void;
	/** The camera as a pin stores it. */
	view(): CameraView;
	/** Move the camera to `view`, animated unless `instant` (reduced motion, snapshots). */
	flyTo(view: CameraView, opts?: { instant?: boolean }): Promise<void>;
	/**
	 * The surface under a screen point (raycast against the loaded meshes), or null. With
	 * `proxy` the ray is cast against the precise geometry loaded by {@link loadPickProxy}.
	 */
	pick(clientX: number, clientY: number, opts?: { proxy?: boolean }): PickResult | null;
	/** The centre of the canvas, for keyboard picking. */
	pickCentre(opts?: { proxy?: boolean }): PickResult | null;
	/** The numbered badges on the model (drawn in screen space, dimmed when hidden behind it). */
	setPins(pins: PinMarker[]): void;
	/** Shaded, clay or wireframe; the lighting preset; the exposure. */
	setLook(look: Partial<LookSetting>): void;
	readonly look: LookSetting;
	/**
	 * Phones (D12): load the `glb_web` geometry only, without textures, for precise picking
	 * while the lighter `glb_mobile` model is shown.
	 */
	loadPickProxy(src: string): Promise<void>;
	/** Free the GPU and every listener. */
	dispose(): void;
}

/** Whether this browser can create a WebGL2 context (the viewer requires it). */
export function hasWebGL2(): boolean {
	try {
		const c = document.createElement('canvas');
		const gl = c.getContext('webgl2');
		const ok = !!gl;
		gl?.getExtension('WEBGL_lose_context')?.loseContext();
		return ok;
	} catch {
		return false;
	}
}

/** Choose `glb_mobile` when `(max-width: 767px)` matches or `deviceMemory <= 4`. */
export function chooseSource(opts: Pick<ViewerOptions, 'src' | 'mobileSrc' | 'preferMobile'>): string {
	if (!opts.mobileSrc) return opts.src;
	const mobile =
		opts.preferMobile ??
		useMobileModel({
			narrow: typeof matchMedia === 'function' && matchMedia('(max-width: 767px)').matches,
			deviceMemory: (navigator as Navigator & { deviceMemory?: number }).deviceMemory
		});
	return mobile ? opts.mobileSrc : opts.src;
}

function disposeObject(root: Object3D) {
	root.traverse((o) => {
		const mesh = o as Object3D & { geometry?: { dispose(): void }; material?: Material | Material[] };
		mesh.geometry?.dispose();
		const mats = Array.isArray(mesh.material) ? mesh.material : mesh.material ? [mesh.material] : [];
		for (const m of mats) {
			for (const value of Object.values(m)) {
				if (value && typeof value === 'object' && (value as Texture).isTexture) (value as Texture).dispose();
			}
			m.dispose();
		}
	});
}

const DEFAULT_LOOK: LookSetting = { mode: 'shaded', lighting: 'studio', exposure: 1 };
const FLY_MS = 350;

/** A pin badge: a numbered round button over the canvas, placed in screen space each frame. */
function makeBadge(onselect?: (id: string) => void): HTMLButtonElement {
	const b = document.createElement('button');
	b.type = 'button';
	b.className = 'pin-badge';
	Object.assign(b.style, {
		position: 'absolute',
		left: '0',
		top: '0',
		width: '44px',
		height: '44px',
		marginLeft: '-22px',
		marginTop: '-22px',
		border: '0',
		background: 'none',
		padding: '0',
		cursor: 'pointer',
		pointerEvents: 'auto',
		display: 'none'
	});
	// Dark with a white ring, the inverse when selected: no colour touches the model.
	Object.assign(b.appendChild(document.createElement('span')).style, {
		display: 'grid',
		placeItems: 'center',
		width: '26px',
		height: '26px',
		margin: '9px',
		borderRadius: '50%',
		border: '2px solid #fff',
		outline: '1px solid #000',
		background: '#141414',
		color: '#fff',
		font: '600 12px/1 system-ui, sans-serif'
	});
	b.addEventListener('click', (e) => {
		e.stopPropagation();
		if (b.dataset.pinId) onselect?.(b.dataset.pinId);
	});
	// A badge never starts an orbit or a pick under it.
	b.addEventListener('pointerdown', (e) => e.stopPropagation());
	return b;
}

/** Nothing new for this long (no bytes, no finished model): the load is given up as failed. */
const MODEL_STALL_MS = 60_000;

/** Create the viewer on `canvas` and load the model. Rejects if WebGL2 is missing or loading fails. */
export async function createViewer(canvas: HTMLCanvasElement, opts: ViewerOptions): Promise<Viewer> {
	// WebGLRenderer (since r163) only creates WebGL2 contexts and throws when it cannot.
	let renderer: WebGLRenderer;
	try {
		renderer = new WebGLRenderer({ canvas, antialias: true, alpha: false });
	} catch {
		throw new Error('webgl2_unavailable');
	}
	renderer.setPixelRatio(opts.pixelRatio ?? Math.min(2, window.devicePixelRatio || 1));
	renderer.toneMapping = NeutralToneMapping;
	renderer.outputColorSpace = SRGBColorSpace;
	renderer.setClearColor(0x1c1c1c, 1);

	let look: LookSetting = { ...DEFAULT_LOOK, ...opts.look, exposure: clampExposure(opts.look?.exposure ?? 1) };
	renderer.toneMappingExposure = look.exposure;

	const scene = new Scene();
	let envMap: Texture = buildEnvironment(renderer, look.lighting as Lighting);
	scene.environment = envMap;

	const camera = new PerspectiveCamera(40, 1, 0.01, 1000);
	const controls = new OrbitControls(camera, canvas);
	controls.enableDamping = false;
	controls.screenSpacePanning = true;

	const ktx2 = new KTX2Loader().setTranscoderPath(opts.transcoderPath ?? TRANSCODER_PATH).detectSupport(renderer);
	// KTX2Loader never answers when its worker dies (a policy or a broken file): hear of it here.
	let onStuck: (why: string) => void = () => {};
	const pool = ktx2.workerPool;
	const setCreator = pool.setWorkerCreator.bind(pool);
	pool.setWorkerCreator = (make) =>
		setCreator(() => {
			const worker = make();
			worker.addEventListener('error', () => onStuck('texture_worker_failed'));
			return worker;
		});
	const loader = new GLTFLoader().setKTX2Loader(ktx2).setMeshoptDecoder(MeshoptDecoder);

	let disposed = false;
	let model: Object3D | null = null;
	let proxy: Object3D | null = null;
	let pins: PinMarker[] = [];
	const badges = new Map<string, HTMLButtonElement>();
	const raycaster = new Raycaster();
	let flight = 0;

	const readView = (): CameraView => ({
		eye: [camera.position.x, camera.position.y, camera.position.z],
		target: [controls.target.x, controls.target.y, controls.target.z],
		fov: camera.fov
	});
	const render = () => {
		if (disposed) return;
		renderer.render(scene, camera);
		placeBadges();
		opts.onview?.(readView());
	};
	const resize = () => {
		const w = canvas.clientWidth || 1;
		const h = canvas.clientHeight || 1;
		renderer.setSize(w, h, false);
		camera.aspect = w / h;
		camera.updateProjectionMatrix();
		render();
	};
	controls.addEventListener('change', render);

	// --- pins ---------------------------------------------------------------------------------
	const toScreen = new Vector3();
	const toCamera = new Vector3();
	function placeBadges() {
		if (!opts.overlay || !model) return;
		const w = canvas.clientWidth || 1;
		const h = canvas.clientHeight || 1;
		for (const m of pins) {
			const el = badges.get(m.id);
			if (!el) continue;
			const at = resolvePinPosition(m.pin, model as never);
			const world = new Vector3(...at.point);
			toScreen.copy(world).project(camera);
			const visible = toScreen.z > -1 && toScreen.z < 1 && Math.abs(toScreen.x) <= 1.1 && Math.abs(toScreen.y) <= 1.1;
			el.style.display = visible ? 'block' : 'none';
			el.style.transform = `translate(${((toScreen.x + 1) / 2) * w}px, ${((1 - toScreen.y) / 2) * h}px)`;
			// Dimmed when the model itself is between the camera and the point.
			toCamera.copy(world).sub(camera.position);
			const dist = toCamera.length();
			raycaster.set(camera.position, toCamera.normalize());
			const hit = raycaster.intersectObject(model, true)[0];
			const hidden = !at.missing && !!hit && hit.distance < dist - Math.max(1e-3, dist * 0.01);
			el.dataset.occluded = hidden ? 'true' : 'false';
			el.style.opacity = hidden ? '0.35' : '1';
			el.dataset.missing = at.missing ? 'true' : 'false';
			Object.assign((el.firstElementChild as HTMLElement).style, {
				background: m.selected ? '#fff' : '#141414',
				color: m.selected ? '#141414' : '#fff',
				borderColor: m.selected ? '#141414' : '#fff',
				outline: m.selected ? '2px solid #fff' : '1px solid #000'
			});
		}
	}
	function setPins(next: PinMarker[]) {
		pins = next;
		if (!opts.overlay) return;
		const keep = new Set(next.map((p) => p.id));
		for (const [id, el] of badges) {
			if (!keep.has(id)) {
				el.remove();
				badges.delete(id);
			}
		}
		for (const m of next) {
			let el = badges.get(m.id);
			if (!el) {
				el = makeBadge(opts.onpinselect);
				opts.overlay.appendChild(el);
				badges.set(m.id, el);
			}
			el.dataset.pinId = m.id;
			el.firstElementChild!.textContent = m.number != null ? String(m.number) : '+';
			const missing = model ? resolvePinPosition(m.pin, model as never).missing : false;
			el.setAttribute('aria-label', missing ? `${m.label}. Model changed since this comment.` : m.label);
			el.setAttribute('aria-pressed', m.selected ? 'true' : 'false');
			el.dataset.selected = m.selected ? 'true' : 'false';
			el.dataset.draft = m.number == null ? 'true' : 'false';
		}
		render();
	}

	// --- look ---------------------------------------------------------------------------------
	const originals = new WeakMap<Mesh, Material | Material[]>();
	const clay = new MeshStandardMaterial({ color: 0xb8b8b8, roughness: 0.9, metalness: 0 });
	const wire = new MeshBasicMaterial({ color: 0xe8e8e8, wireframe: true });
	function applyMode(mode: LookSetting['mode']) {
		model?.traverse((o) => {
			const mesh = o as Mesh;
			if (!mesh.isMesh) return;
			if (!originals.has(mesh)) originals.set(mesh, mesh.material);
			mesh.material = mode === 'clay' ? clay : mode === 'wireframe' ? wire : (originals.get(mesh) as Material | Material[]);
		});
	}
	function setLook(next: Partial<LookSetting>) {
		const merged: LookSetting = { ...look, ...next, exposure: clampExposure(next.exposure ?? look.exposure) };
		if (merged.lighting !== look.lighting) {
			const old = envMap;
			envMap = buildEnvironment(renderer, merged.lighting as Lighting);
			scene.environment = envMap;
			old.dispose();
		}
		if (merged.mode !== look.mode) applyMode(merged.mode);
		renderer.toneMappingExposure = merged.exposure;
		look = merged;
		render();
	}

	const cleanup = () => {
		disposed = true;
		cancelAnimationFrame(flight);
		controls.removeEventListener('change', render);
		controls.dispose();
		for (const el of badges.values()) el.remove();
		badges.clear();
		if (model) {
			applyMode('shaded');
			scene.remove(model);
			disposeObject(model);
		}
		if (proxy) {
			scene.remove(proxy);
			disposeObject(proxy);
		}
		clay.dispose();
		wire.dispose();
		envMap.dispose();
		ktx2.dispose();
		renderer.dispose();
		renderer.forceContextLoss();
	};

	const loadedSrc = chooseSource(opts);
	let stalled: ReturnType<typeof setTimeout> | undefined;
	try {
		const gltf = await new Promise<Awaited<ReturnType<typeof loader.loadAsync>>>((resolve, reject) => {
			onStuck = (why) => reject(new Error(why));
			const waitOn = () => {
				clearTimeout(stalled);
				stalled = setTimeout(() => onStuck('model_load_stalled'), MODEL_STALL_MS);
			};
			waitOn();
			loader.loadAsync(loadedSrc, waitOn).then(resolve, reject);
		});
		model = gltf.scene;
	} catch (e) {
		cleanup();
		throw e;
	} finally {
		clearTimeout(stalled);
	}
	scene.add(model);
	if (look.mode !== 'shaded') applyMode(look.mode);

	// Frame the model: look at its centre from the front, a little above, at a distance that fits
	// its bounding sphere in the vertical field of view.
	const box = new Box3().setFromObject(model);
	const centre = box.getCenter(new Vector3());
	const radius = Math.max(1e-3, box.getSize(new Vector3()).length() / 2);
	const distance = radius / Math.sin(((camera.fov / 2) * Math.PI) / 180);
	camera.near = distance / 100;
	camera.far = distance * 100;
	camera.position.copy(centre).add(new Vector3(0, radius * 0.35, distance));
	controls.target.copy(centre);
	controls.minDistance = radius * 0.2;
	controls.maxDistance = distance * 8;
	camera.updateProjectionMatrix();
	controls.update();
	controls.saveState();
	resize();

	// --- picking ------------------------------------------------------------------------------
	const ndc = new Vector2();
	function pick(clientX: number, clientY: number, o?: { proxy?: boolean }): PickResult | null {
		const root = o?.proxy ? proxy : model;
		if (!root) return null;
		const r = canvas.getBoundingClientRect();
		if (!(r.width > 0 && r.height > 0)) return null;
		ndc.set(((clientX - r.left) / r.width) * 2 - 1, -(((clientY - r.top) / r.height) * 2 - 1));
		raycaster.setFromCamera(ndc, camera);
		// The proxy is never drawn (`visible = false`), but a ray does not care.
		const hit = raycaster.intersectObject(root, true).find((h) => (h.object as Mesh).isMesh);
		if (!hit) return null;
		const local = hit.object.worldToLocal(hit.point.clone());
		const n = hit.face?.normal;
		return {
			meshPath: meshPath(hit.object as never, root as never),
			faceIndex: hit.faceIndex ?? null,
			localPoint: [local.x, local.y, local.z],
			normal: n ? [n.x, n.y, n.z] : null
		};
	}

	const offset = new Vector3();
	const spherical = new Spherical();
	const viewer: Viewer = {
		loadedSrc,
		get look() {
			return look;
		},
		resetView() {
			cancelAnimationFrame(flight);
			controls.reset();
			render();
		},
		orbit(azimuth, polar) {
			offset.copy(camera.position).sub(controls.target);
			spherical.setFromVector3(offset);
			spherical.theta += azimuth;
			spherical.phi = Math.min(Math.PI - 0.01, Math.max(0.01, spherical.phi + polar));
			offset.setFromSpherical(spherical);
			camera.position.copy(controls.target).add(offset);
			controls.update();
			render();
		},
		zoom(factor) {
			offset.copy(camera.position).sub(controls.target);
			const len = Math.min(controls.maxDistance, Math.max(controls.minDistance, offset.length() * factor));
			offset.setLength(len);
			camera.position.copy(controls.target).add(offset);
			controls.update();
			render();
		},
		view: readView,
		flyTo(to, o) {
			cancelAnimationFrame(flight);
			const from = viewer.view();
			const set = (eye: Vec3, target: Vec3, fov: number) => {
				camera.position.set(...eye);
				controls.target.set(...target);
				camera.fov = fov;
				camera.updateProjectionMatrix();
				controls.update();
				render();
			};
			if (o?.instant) {
				set(to.eye, to.target, to.fov);
				return Promise.resolve();
			}
			return new Promise<void>((done) => {
				const t0 = performance.now();
				const lerp = (a: Vec3, b: Vec3, k: number): Vec3 => [
					a[0] + (b[0] - a[0]) * k,
					a[1] + (b[1] - a[1]) * k,
					a[2] + (b[2] - a[2]) * k
				];
				const tick = (now: number) => {
					const k = Math.min(1, (now - t0) / FLY_MS);
					if (k >= 1) {
						set(to.eye, to.target, to.fov);
						done();
						return;
					}
					const e = k * k * (3 - 2 * k);
					set(lerp(from.eye, to.eye, e), lerp(from.target, to.target, e), from.fov + (to.fov - from.fov) * e);
					flight = requestAnimationFrame(tick);
				};
				flight = requestAnimationFrame(tick);
			});
		},
		pick,
		pickCentre(o) {
			const r = canvas.getBoundingClientRect();
			return pick(r.left + r.width / 2, r.top + r.height / 2, o);
		},
		setPins,
		setLook,
		async loadPickProxy(src) {
			if (proxy) return;
			// Geometry only: the textures of every material are dropped before they are fetched.
			const geometryOnly = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
			geometryOnly.register(
				(parser) =>
					({
						name: 'XP_skip_textures',
						beforeRoot() {
							const json = parser.json as {
								textures?: unknown;
								images?: unknown;
								samplers?: unknown;
								materials?: unknown[];
							};
							const strip = (o: unknown) => {
								if (!o || typeof o !== 'object') return;
								for (const [k, v] of Object.entries(o)) {
									if (k.endsWith('Texture')) delete (o as Record<string, unknown>)[k];
									else strip(v);
								}
							};
							json.materials?.forEach(strip);
							delete json.textures;
							delete json.images;
							delete json.samplers;
							return null;
						}
					}) as never
			);
			const gltf = await geometryOnly.loadAsync(src);
			if (disposed) {
				disposeObject(gltf.scene);
				return;
			}
			const holder = new Group();
			holder.add(gltf.scene);
			holder.visible = false;
			scene.add(holder);
			holder.updateMatrixWorld(true);
			proxy = holder;
		},
		resize,
		render,
		dispose: cleanup
	};
	opts.onReady?.();
	return viewer;
}

export { findNode };
