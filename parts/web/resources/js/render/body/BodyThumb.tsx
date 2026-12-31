import { useEffect, useRef, useState } from 'react';

import type { Body, BodyShape } from '@/types/ir';
import { CANVAS } from '../colours';
import { round } from '../geometry';

/** A body at the size of an icon: a block is drawn here, a model file is rendered once and kept as an image. */
export default function BodyThumb({ body }: { body: Body }) {
    if (body.shape.kind !== 'model') return <Block shape={body.shape} />;
    return <ModelImage body={body} />;
}

function ModelImage({ body }: { body: Body }) {
    const host = useRef<HTMLDivElement>(null);
    const [image, setImage] = useState<string | null>(null);
    const [failed, setFailed] = useState(false);

    useEffect(() => {
        const el = host.current;
        if (!el) return;
        let gone = false;
        const observer = new IntersectionObserver(([entry]) => {
            if (!entry.isIntersecting) return;
            observer.disconnect();
            import('./thumbnails')
                .then(({ thumbnail }) => thumbnail(body, () => gone))
                .then((url) => !gone && url && setImage(url))
                .catch(() => !gone && setFailed(true));
        });
        observer.observe(el);
        return () => {
            gone = true;
            observer.disconnect();
        };
    }, [body]);

    return (
        <div ref={host} className="grid h-full w-full place-items-center" style={{ background: CANVAS }}>
            {image ? (
                <img src={image} alt="" className="h-full w-full object-contain" />
            ) : (
                <span className={`text-[10px] text-slate-400 ${failed ? '' : 'animate-pulse'}`}>3D</span>
            )}
        </div>
    );
}

const COS = Math.cos(Math.PI / 6);

/** The block in isometric projection, light from the upper left. */
function Block({ shape }: { shape: Exclude<BodyShape, { kind: 'model' }> }) {
    const [l, w, h] = [shape.length / 2, shape.width / 2, shape.height];
    const at = (x: number, y: number, z: number) => [(x + y) * COS, (y - x) * -0.5 - z] as const;
    const corners = {
        top: [at(-l, -w, h), at(l, -w, h), at(l, w, h), at(-l, w, h)],
        front: [at(-l, -w, h), at(l, -w, h), at(l, -w, 0), at(-l, -w, 0)],
        side: [at(l, -w, h), at(l, w, h), at(l, w, 0), at(l, -w, 0)],
    };
    const all = Object.values(corners).flat();
    const xs = all.map((p) => p[0]);
    const ys = all.map((p) => p[1]);
    const size = Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)) * 1.3;
    const cx = (Math.max(...xs) + Math.min(...xs)) / 2;
    const cy = (Math.max(...ys) + Math.min(...ys)) / 2;
    const points = (face: (readonly [number, number])[]) => face.map((p) => `${round(p[0])},${round(p[1])}`).join(' ');
    return (
        <svg
            viewBox={`${cx - size / 2} ${cy - size / 2} ${size} ${size}`}
            className="h-full w-full"
            style={{ background: CANVAS }}
            aria-hidden
        >
            <polygon points={points(corners.top)} fill="#71717a" />
            <polygon points={points(corners.front)} fill="#52525b" />
            <polygon points={points(corners.side)} fill="#3f3f46" />
        </svg>
    );
}
