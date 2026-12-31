import { Link, router } from '@inertiajs/react';
import { useRef } from 'react';
import type { FormEvent } from 'react';

import { Icon, buttonClass, linkClass } from '@/components/ui';
import AppLayout, { useSearchKey } from '@/layouts/AppLayout';

export default function Home() {
    const field = useRef<HTMLInputElement>(null);
    useSearchKey(field);
    const submit = (event: FormEvent) => {
        event.preventDefault();
        const q = field.current?.value.trim() ?? '';
        router.get('/parts', q ? { q } : {});
    };

    return (
        <AppLayout title="Search" bare search={false}>
            <div className="mx-auto flex w-full max-w-2xl flex-col gap-4 pt-[12vh]">
                <h1 className="text-xl font-semibold tracking-tight">Find a part and its CAD models</h1>
                <form onSubmit={submit} role="search" className="flex gap-2">
                    <div className="relative min-w-0 flex-1">
                        <Icon name="search" className="absolute top-3.5 left-3 size-5 text-ink-3" />
                        <input
                            ref={field}
                            type="search"
                            autoFocus
                            aria-label="Part number, manufacturer or distributor number"
                            placeholder="Part number, manufacturer, C51118"
                            className="h-12 w-full rounded-md border border-line-strong bg-panel pr-3 pl-10 text-base placeholder:text-ink-3"
                        />
                    </div>
                    <button type="submit" className={`${buttonClass} h-12 px-5`}>
                        Search
                    </button>
                </form>
                <p className="text-sm text-ink-2">
                    A whole board?{' '}
                    <Link href="/lists" className={linkClass}>
                        Paste a parts list
                    </Link>
                    , or{' '}
                    <Link href="/parts" className={linkClass}>
                        browse all parts
                    </Link>
                    .
                </p>
            </div>
        </AppLayout>
    );
}
