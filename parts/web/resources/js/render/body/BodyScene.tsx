import { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';

import { CANVAS, COMPARE_B } from '../colours';
import type { BodyView, FootprintView, RenderProps } from '../types';
import { CANVAS_CLASS } from '../svg';
import { MetaLine } from '../widgets';
import { addLights, buildBody, disposeScene, footprintGroup, frame, placeholder } from './model';

type Status = { kind: 'loading' | 'error' | 'notice'; text: string } | null;

export default function BodyScene({
    view,
    compare,
    mode = 'full',
    footprint,
}: RenderProps<BodyView> & { footprint?: FootprintView }) {
    const host = useRef<HTMLDivElement>(null);
    const [status, setStatus] = useState<Status>({ kind: 'loading', text: 'Loading the 3D model…' });
    const full = mode === 'full';

    useEffect(() => {
        const el = host.current;
        if (!el) return;
        let disposed = false;

        let renderer: THREE.WebGLRenderer;
        try {
            renderer = new THREE.WebGLRenderer({ antialias: true });
        } catch {
            setStatus({ kind: 'error', text: 'This browser has no WebGL, so the 3D model cannot be drawn.' });
            return;
        }
        renderer.setPixelRatio(window.devicePixelRatio);
        renderer.setSize(el.clientWidth, el.clientHeight);
        el.appendChild(renderer.domElement);

        const scene = new THREE.Scene();
        scene.background = new THREE.Color(CANVAS);
        const camera = new THREE.PerspectiveCamera(35, el.clientWidth / Math.max(el.clientHeight, 1), 0.01, 2000);
        camera.up.set(0, 0, 1);
        addLights(scene);

        if (footprint) scene.add(footprintGroup(footprint.footprint));
        const bodies = new THREE.Group();
        scene.add(bodies);
        // Until the model is there, a pale block over the pads keeps the view from being empty or jumping.
        const waiting = placeholder(footprint?.footprint ?? null);
        scene.add(waiting);

        const controls = new OrbitControls(camera, renderer.domElement);
        controls.enableDamping = true;
        // A panel sits in a scrolling page, so the wheel stays the page's.
        controls.enableZoom = full;
        if (!full) renderer.domElement.style.touchAction = 'pan-y';

        const fit = () => controls.target.copy(frame(camera, bodies.children.length ? bodies : waiting));
        fit();

        const load = async () => {
            setStatus({ kind: 'loading', text: 'Loading the 3D model…' });
            const notices: string[] = [];
            const own = await buildBody(view.body, null, notices);
            if (disposed) return;
            bodies.add(own);
            if (compare) {
                const other = await buildBody(compare.body, COMPARE_B, notices);
                if (disposed) return;
                bodies.add(other);
            }
            waiting.removeFromParent();
            disposeScene(waiting);
            fit();
            setStatus(notices.length ? { kind: 'notice', text: notices.join(' ') } : null);
        };
        load().catch((error: unknown) => {
            if (!disposed) setStatus({ kind: 'error', text: error instanceof Error ? error.message : String(error) });
        });

        renderer.setAnimationLoop(() => {
            controls.update();
            renderer.render(scene, camera);
        });

        const resize = new ResizeObserver(() => {
            const w = el.clientWidth;
            const h = el.clientHeight;
            if (w === 0 || h === 0) return;
            renderer.setSize(w, h);
            camera.aspect = w / h;
            camera.updateProjectionMatrix();
        });
        resize.observe(el);

        return () => {
            disposed = true;
            resize.disconnect();
            renderer.setAnimationLoop(null);
            controls.dispose();
            disposeScene(scene);
            renderer.dispose();
            renderer.domElement.remove();
        };
    }, [view, compare, footprint, full]);

    return (
        <div className={full ? 'flex flex-col gap-2' : 'h-full'}>
            <div className={full ? 'relative' : 'relative h-full'}>
                <div
                    ref={host}
                    role="img"
                    aria-label="3D model"
                    aria-busy={status?.kind === 'loading'}
                    className={full ? `${CANVAS_CLASS} overflow-hidden` : 'h-full w-full overflow-hidden'}
                />
                {view.body.degraded && (
                    <span className="absolute top-2 left-2 rounded bg-black/60 px-2 py-0.5 text-xs text-amber-200">
                        Simple block from the package size
                    </span>
                )}
                {status && (
                    <span
                        className={`absolute right-2 bottom-2 left-2 rounded px-2 py-1 text-xs ${
                            status.kind === 'error' ? 'bg-red-700 text-white' : 'bg-black/60 text-slate-100'
                        }`}
                    >
                        {status.text}
                    </span>
                )}
            </div>
            {full && (
                <>
                    <MetaLine meta={view.meta} label={compare ? 'A' : undefined} />
                    {compare && <MetaLine meta={compare.meta} label="B" colour={COMPARE_B} />}
                </>
            )}
        </div>
    );
}
