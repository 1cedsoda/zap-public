import * as THREE from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { VRMLLoader } from 'three/examples/jsm/loaders/VRMLLoader.js';
import occtWasmUrl from 'occt-import-js/dist/occt-import-js.wasm?url';

import { rawUrl } from '@/lib/format';
import type { Body, Footprint, Pt } from '@/types/ir';
import { ROLE_COLOURS } from '../colours';
import { arcPoints, hasRole, padPolygon } from '../geometry';

const BODY_COLOUR = '#3f3f46';
const LEAD_COLOUR = '#d4d4d8';
const BOARD_COLOUR = '#14532d';
// KiCad's VRML models are drawn in units of 0.1 inch.
const VRML_UNIT = 2.54;

export function addLights(scene: THREE.Scene) {
    scene.add(new THREE.AmbientLight(0xffffff, 0.7));
    const key = new THREE.DirectionalLight(0xffffff, 1.6);
    key.position.set(20, -30, 40);
    scene.add(key);
    const fill = new THREE.DirectionalLight(0xffffff, 0.6);
    fill.position.set(-25, 20, 15);
    scene.add(fill);
}

/** Look at `subject` from the front right above; returns the point looked at. */
export function frame(camera: THREE.PerspectiveCamera, subject: THREE.Object3D): THREE.Vector3 {
    const box = new THREE.Box3().setFromObject(subject);
    if (box.isEmpty()) box.set(new THREE.Vector3(-2, -2, 0), new THREE.Vector3(2, 2, 1));
    const centre = box.getCenter(new THREE.Vector3());
    const size = box.getSize(new THREE.Vector3()).length();
    camera.position.set(centre.x + size * 0.9, centre.y - size * 1.3, centre.z + size * 1.1);
    camera.near = size / 100;
    camera.far = size * 100;
    camera.updateProjectionMatrix();
    camera.lookAt(centre);
    return centre;
}

export function disposeScene(scene: THREE.Object3D) {
    scene.traverse((object) => {
        if (object instanceof THREE.Mesh || object instanceof THREE.LineSegments) {
            object.geometry.dispose();
            const materials = Array.isArray(object.material) ? object.material : [object.material];
            materials.forEach((material: THREE.Material) => material.dispose());
        }
    });
}

/** A pale block about where the body will be. */
export function placeholder(footprint: Footprint | null): THREE.Mesh {
    const box = new THREE.Box3();
    for (const { at } of footprint?.pads ?? []) box.expandByPoint(new THREE.Vector3(at.x, at.y, 0));
    if (box.isEmpty()) box.set(new THREE.Vector3(-2, -2, 0), new THREE.Vector3(2, 2, 0));
    const size = box.getSize(new THREE.Vector3()).max(new THREE.Vector3(0.5, 0.5, 0));
    const height = Math.max(Math.min(size.x, size.y) * 0.4, 0.3);
    const mesh = new THREE.Mesh(
        new THREE.BoxGeometry(size.x, size.y, height),
        new THREE.MeshStandardMaterial({ color: LEAD_COLOUR, transparent: true, opacity: 0.18, depthWrite: false }),
    );
    const centre = box.getCenter(new THREE.Vector3());
    mesh.position.set(centre.x, centre.y, height / 2);
    return mesh;
}
/** A body in footprint coordinates: millimetres, z up from the board surface. */
export async function buildBody(body: Body, tint: string | null, notices: string[]): Promise<THREE.Object3D> {
    const group = new THREE.Group();
    const shape = body.shape;
    switch (shape.kind) {
        case 'box':
            group.add(box(shape.length, shape.width, shape.height, shape.standoff, tint ?? BODY_COLOUR, tint));
            break;
        case 'box_with_leads':
            group.add(box(shape.length, shape.width, shape.height, shape.standoff, tint ?? BODY_COLOUR, tint));
            for (const [a, b, thickness] of shape.leads) group.add(lead(a, b, thickness, tint));
            break;
        case 'model':
            group.add(await loadModel(shape.artifact, shape.format, tint, notices));
            break;
    }
    group.applyMatrix4(placement(body));
    return group;
}

/**
 * KiCad places a model by offset (mm), then rotation (degrees, applied z, y, x with negated angles), then
 * scale. Unverified against KiCad's source; checked by eye against footprints.
 */
function placement(body: Body): THREE.Matrix4 {
    const [ox, oy, oz] = body.offset;
    const [rx, ry, rz] = body.rotation.map((deg) => (-deg * Math.PI) / 180);
    const [sx, sy, sz] = body.scale.map((s) => (s === 0 ? 1 : s));
    return new THREE.Matrix4()
        .makeTranslation(ox, oy, oz)
        .multiply(new THREE.Matrix4().makeRotationZ(rz))
        .multiply(new THREE.Matrix4().makeRotationY(ry))
        .multiply(new THREE.Matrix4().makeRotationX(rx))
        .multiply(new THREE.Matrix4().makeScale(sx, sy, sz));
}

function material(colour: string, tint: string | null, metal = false): THREE.MeshStandardMaterial {
    return new THREE.MeshStandardMaterial({
        color: colour,
        roughness: metal ? 0.35 : 0.7,
        metalness: metal ? 0.8 : 0.05,
        transparent: tint !== null,
        opacity: tint ? 0.55 : 1,
    });
}

function box(length: number, width: number, height: number, standoff: number, colour: string, tint: string | null) {
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(length, width, height), material(colour, tint));
    mesh.position.set(0, 0, standoff + height / 2);
    return mesh;
}

/** A lead as a small box between two corners on the board, `thickness` high. */
function lead(a: Pt, b: Pt, thickness: number, tint: string | null) {
    const w = Math.max(Math.abs(b.x - a.x), 0.01);
    const h = Math.max(Math.abs(b.y - a.y), 0.01);
    const t = Math.max(thickness, 0.01);
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(w, h, t), material(tint ?? LEAD_COLOUR, tint, true));
    mesh.position.set((a.x + b.x) / 2, (a.y + b.y) / 2, t / 2);
    return mesh;
}

async function loadModel(
    artifact: string,
    format: string,
    tint: string | null,
    notices: string[],
): Promise<THREE.Object3D> {
    const response = await fetch(rawUrl(artifact));
    if (response.status === 403)
        throw new Error(`The licence does not allow showing this model: ${await response.text()}`);
    if (!response.ok) throw new Error(`Model ${artifact} could not be loaded (${response.status}).`);

    let object: THREE.Object3D;
    switch (format.toLowerCase()) {
        case 'wrl':
        case 'vrml': {
            object = new VRMLLoader().parse(await response.text(), '');
            object.scale.multiplyScalar(VRML_UNIT);
            break;
        }
        case 'glb':
        case 'gltf': {
            const gltf = await new GLTFLoader().parseAsync(await response.arrayBuffer(), '');
            object = gltf.scene;
            break;
        }
        case 'step':
        case 'stp':
            object = await loadStep(new Uint8Array(await response.arrayBuffer()));
            break;
        default:
            notices.push(`Model format "${format}" cannot be shown in the browser.`);
            return new THREE.Group();
    }

    if (tint) {
        object.traverse((child) => {
            if (child instanceof THREE.Mesh) child.material = material(tint, tint);
        });
    }
    const wrapper = new THREE.Group();
    wrapper.add(object);
    return wrapper;
}

// occt-import-js (LGPL-2.1, OpenCascade compiled to WebAssembly, ~10 MB) is fetched only for STEP models.
async function loadStep(content: Uint8Array): Promise<THREE.Object3D> {
    const { default: occtimportjs } = await import('occt-import-js');
    const occt = await occtimportjs({ locateFile: () => occtWasmUrl });
    const result = occt.ReadStepFile(content, null);
    if (!result.success) throw new Error('The STEP file could not be read.');
    const group = new THREE.Group();
    for (const mesh of result.meshes) {
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute('position', new THREE.Float32BufferAttribute(mesh.attributes.position.array, 3));
        if (mesh.attributes.normal) {
            geometry.setAttribute('normal', new THREE.Float32BufferAttribute(mesh.attributes.normal.array, 3));
        }
        geometry.setIndex(mesh.index.array);
        if (!mesh.attributes.normal) geometry.computeVertexNormals();
        const colour = mesh.color ? new THREE.Color(...mesh.color) : new THREE.Color(BODY_COLOUR);
        group.add(new THREE.Mesh(geometry, new THREE.MeshStandardMaterial({ color: colour, roughness: 0.6 })));
    }
    return group;
}

/** The footprint under the body: a board patch, pads as flat shapes, outlines as lines, at z = 0. */
export function footprintGroup(footprint: Footprint): THREE.Group {
    const group = new THREE.Group();
    const extent = footprint.pads.flatMap((pad) => padPolygon(pad, 12));
    const xs = extent.map((p) => p.x);
    const ys = extent.map((p) => p.y);
    if (xs.length) {
        const w = Math.max(...xs) - Math.min(...xs) + 4;
        const h = Math.max(...ys) - Math.min(...ys) + 4;
        const board = new THREE.Mesh(
            new THREE.PlaneGeometry(w, h),
            new THREE.MeshStandardMaterial({ color: BOARD_COLOUR, roughness: 0.9 }),
        );
        board.position.set((Math.max(...xs) + Math.min(...xs)) / 2, (Math.max(...ys) + Math.min(...ys)) / 2, -0.01);
        group.add(board);
    }

    const copper = new THREE.MeshStandardMaterial({ color: ROLE_COLOURS.copper, metalness: 0.7, roughness: 0.35 });
    for (const pad of footprint.pads) {
        if (!hasRole(pad.layers, 'copper')) continue;
        const outline = padPolygon(pad, 24).map((p) => new THREE.Vector2(p.x, p.y));
        const mesh = new THREE.Mesh(new THREE.ShapeGeometry(new THREE.Shape(outline)), copper);
        mesh.position.z = 0.005;
        group.add(mesh);
    }

    const segments: number[] = [];
    const push = (a: Pt, b: Pt) => segments.push(a.x, a.y, 0.01, b.x, b.y, 0.01);
    for (const drawn of footprint.graphics) {
        if (drawn.layer.role !== 'silkscreen' && drawn.layer.role !== 'fabrication') continue;
        const g = drawn.graphic;
        switch (g.kind) {
            case 'line':
                push(g.a, g.b);
                break;
            case 'rect': {
                const c = [g.a, { x: g.b.x, y: g.a.y }, g.b, { x: g.a.x, y: g.b.y }];
                c.forEach((p, i) => push(p, c[(i + 1) % 4]));
                break;
            }
            case 'circle': {
                const n = 32;
                for (let i = 0; i < n; i++) {
                    const a0 = (2 * Math.PI * i) / n;
                    const a1 = (2 * Math.PI * (i + 1)) / n;
                    push(
                        { x: g.center.x + g.radius * Math.cos(a0), y: g.center.y + g.radius * Math.sin(a0) },
                        { x: g.center.x + g.radius * Math.cos(a1), y: g.center.y + g.radius * Math.sin(a1) },
                    );
                }
                break;
            }
            case 'arc': {
                const points = arcPoints(g.start, g.mid, g.end);
                points.slice(1).forEach((p, i) => push(points[i], p));
                break;
            }
            case 'poly':
                g.points.forEach((p, i) => {
                    if (i > 0 || g.fill) push(g.points[(i + g.points.length - 1) % g.points.length], p);
                });
                break;
            case 'text':
                break;
        }
    }
    if (segments.length) {
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute('position', new THREE.Float32BufferAttribute(segments, 3));
        group.add(new THREE.LineSegments(geometry, new THREE.LineBasicMaterial({ color: ROLE_COLOURS.silkscreen })));
    }
    return group;
}
