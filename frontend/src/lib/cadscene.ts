import { ACESFilmicToneMapping, BufferAttribute, BufferGeometry, DoubleSide, Mesh, MeshStandardMaterial, PerspectiveCamera, PMREMGenerator, Scene, Vector3, WebGLRenderer } from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { cadTones, standing, type CadTone } from './caddraw';
// A shape in 3D in the page, drawn by the graphics card: turned with a finger or the mouse, moved with two or the right button, and
// brought nearer with a pinch or the wheel. It draws only when something moves, so an open design does not drain a phone.
export class CadScene {
 private renderer: WebGLRenderer; private scene = new Scene(); private camera = new PerspectiveCamera(35, 1, 0.1, 1000); private controls: OrbitControls;
 private metal = new MeshStandardMaterial({ metalness: 1, roughness: 0.24, flatShading: true, side: DoubleSide });
 private shape = new BufferGeometry(); private sizes: ResizeObserver; private frame = 0; private start = new Vector3();
 /** The box it fits in, in the file's own measure. */
 size: [number, number, number];
 // tri is moved to the middle where it stands, so it is the scene's from now on.
 constructor(private box: HTMLElement, tri: Float32Array, tone: CadTone) {
  const { lo, hi, ext, above, eye } = standing(tri);
  this.size = ext;
  for (let i = 0; i < tri.length; i++) tri[i] -= (lo[i % 3] + hi[i % 3]) / 2;
  this.shape.setAttribute('position', new BufferAttribute(tri, 3));
  const heavy = tri.length > 13_500_000;
  this.renderer = new WebGLRenderer({ antialias: !heavy, alpha: true, powerPreference: 'high-performance' });
  this.renderer.setPixelRatio(heavy ? 1 : Math.min(devicePixelRatio, 2));
  this.renderer.toneMapping = ACESFilmicToneMapping;
  // A room with soft lamps is what the metal mirrors: without one it would be black.
  const light = new PMREMGenerator(this.renderer), room = new RoomEnvironment();
  this.scene.environment = light.fromScene(room, 0.04).texture; room.dispose(); light.dispose();
  this.scene.add(new Mesh(this.shape, this.metal));
  const far = Math.hypot(...ext) / 2, away = far / Math.sin(this.camera.fov * Math.PI / 360) * 1.05;
  this.camera.near = away / 200; this.camera.far = away * 20; this.camera.up.set(...above);
  this.start.set(...eye).multiplyScalar(away);
  this.camera.position.copy(this.start);
  this.controls = new OrbitControls(this.camera, this.renderer.domElement);
  this.controls.minDistance = far * 0.05; this.controls.maxDistance = away * 6; this.controls.autoRotateSpeed = 3;
  this.controls.addEventListener('change', this.ask);
  this.renderer.domElement.classList.add('block', 'touch-none');
  box.append(this.renderer.domElement);
  this.sizes = new ResizeObserver(() => this.fit()); this.sizes.observe(box);
  this.tone(tone); this.fit();
 }
 private ask = () => { if (!this.frame) this.frame = requestAnimationFrame(this.draw); };
 private draw = () => { this.frame = 0; if (this.controls.autoRotate) { this.controls.update(); this.ask(); } this.renderer.render(this.scene, this.camera); };
 private fit() {
  const w = Math.max(1, this.box.clientWidth), h = Math.max(1, this.box.clientHeight);
  this.renderer.setSize(w, h); this.camera.aspect = w / h;
  // On a box taller than wide the sides would be cut off: seen from the same place, the view opens wider.
  this.camera.zoom = Math.min(1, w / h); this.camera.updateProjectionMatrix(); this.ask();
 }
 tone(t: CadTone) { const [r, g, b] = cadTones[t].rgb; this.metal.color.set(`rgb(${r},${g},${b})`); this.ask(); }
 spin(on: boolean) { this.controls.autoRotate = on; this.ask(); }
 reset() { this.controls.target.set(0, 0, 0); this.camera.position.copy(this.start); this.controls.update(); this.ask(); }
 close() {
  cancelAnimationFrame(this.frame); this.frame = -1; this.sizes.disconnect(); this.controls.dispose(); this.shape.dispose(); this.metal.dispose(); this.scene.environment?.dispose();
  this.renderer.dispose(); this.renderer.forceContextLoss(); this.renderer.domElement.remove();
 }
}
