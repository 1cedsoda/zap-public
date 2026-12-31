import * as THREE from 'three';

import type { Body } from '@/types/ir';
import { CANVAS } from '../colours';
import { addLights, buildBody, disposeScene, frame } from './model';

const SIZE = 128;
const CACHE = 'zs-body-thumbnails-1';

let renderer: THREE.WebGLRenderer | null = null;
let queue: Promise<unknown> = Promise.resolve();
const known = new Map<string, string>();

/**
 * The model as an image, rendered one after another on one shared context: browsers allow only a handful
 * of WebGL contexts. Kept by content hash, so a model is converted once per browser. `gone` lets a row
 * that left the page skip its turn.
 */
export function thumbnail(body: Body, gone: () => boolean): Promise<string | null> {
    const key = JSON.stringify([body.shape, body.offset, body.rotation, body.scale]);
    const ready = known.get(key);
    if (ready) return Promise.resolve(ready);
    const turn = queue.then(async () => {
        if (gone()) return null;
        const url = known.get(key) ?? (await stored(key)) ?? (await render(body, key));
        known.set(key, url);
        return url;
    });
    queue = turn.catch(() => undefined);
    return turn;
}

const address = (key: string) => `/__thumbnail/${encodeURIComponent(key)}`;

async function stored(key: string): Promise<string | null> {
    // The Cache API exists only in secure contexts...
    if (!('caches' in window)) return null;
    const hit = await (await caches.open(CACHE)).match(address(key));
    return hit ? URL.createObjectURL(await hit.blob()) : null;
}

async function render(body: Body, key: string): Promise<string> {
    renderer ??= new THREE.WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
    renderer.setSize(SIZE, SIZE);
    const scene = new THREE.Scene();
    scene.background = new THREE.Color(CANVAS);
    addLights(scene);
    const model = await buildBody(body, null, []);
    scene.add(model);
    const camera = new THREE.PerspectiveCamera(30, 1, 0.01, 2000);
    camera.up.set(0, 0, 1);
    frame(camera, model);
    renderer.render(scene, camera);
    const canvas = renderer.domElement;
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
    disposeScene(scene);
    if (!blob) throw new Error('The browser gave no image.');
    if ('caches' in window) await (await caches.open(CACHE)).put(address(key), new Response(blob));
    return URL.createObjectURL(blob);
}
