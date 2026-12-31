import { Suspense, lazy } from 'react';

import type { BodyView, FootprintView, RenderProps } from '../types';
import BodyThumb from './BodyThumb';

// three.js is large; it loads only when a body is drawn, never with the page.
const BodyScene = lazy(() => import('./BodyScene'));

export default function Body(props: RenderProps<BodyView> & { footprint?: FootprintView }) {
    if (props.mode === 'thumb') return <BodyThumb body={props.view.body} />;
    const size = props.mode === 'panel' ? 'h-full' : 'aspect-[4/3] rounded-md';
    return (
        <Suspense fallback={<div className={`w-full animate-pulse bg-slate-800 ${size}`} />}>
            <BodyScene {...props} />
        </Suspense>
    );
}
