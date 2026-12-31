import { Head, Link, router, usePage } from '@inertiajs/react';
import { useEffect, useRef } from 'react';
import type { FormEvent, ReactNode } from 'react';

import { Icon } from '@/components/ui';

const MAIN = [
    { href: '/parts', label: 'Parts' },
    { href: '/lists', label: 'Parts lists' },
];
const DATA = [
    { href: '/review', label: 'Review' },
    { href: '/conflicts', label: 'Conflicts' },
    { href: '/sources', label: 'Sources' },
];

type Props = {
    title: string;
    /** The page shows its own heading. */
    bare?: boolean;
    /** The page has its own search field. */
    search?: boolean;
    intro?: ReactNode;
    actions?: ReactNode;
    children: ReactNode;
};

export default function AppLayout({ title, bare = false, search = true, intro, actions, children }: Props) {
    const page = usePage<{ user: string | null }>();
    const { toast } = page.flash;
    const path = page.url.split('?')[0];

    const item = ({ href, label }: { href: string; label: string }) => (
        <Link
            key={href}
            href={href}
            aria-current={path.startsWith(href) ? 'page' : undefined}
            className="rounded px-2 py-1.5 text-sm whitespace-nowrap text-ink-2 hover:text-ink aria-[current]:font-semibold aria-[current]:text-ink"
        >
            {label}
        </Link>
    );

    return (
        <div className="min-h-screen">
            <Head title={`${title} · ZapSourcing`} />
            <a href="#main" className="sr-only focus:not-sr-only focus:absolute focus:z-50 focus:bg-panel focus:p-2">
                Skip to the content
            </a>
            <header className="border-b border-line bg-panel">
                <div className="mx-auto flex max-w-7xl flex-wrap items-center gap-x-5 px-4 py-2 sm:flex-nowrap">
                    <Link href="/" className="mr-auto rounded py-1 font-semibold tracking-tight sm:mr-0">
                        ZapSourcing
                    </Link>
                    <nav
                        aria-label="Main"
                        className="order-last -mx-2 flex w-full overflow-x-auto sm:order-none sm:w-auto"
                    >
                        {MAIN.map(item)}
                        <span className="mx-1.5 my-2 w-px shrink-0 bg-line" />
                        {DATA.map(item)}
                    </nav>
                    {search && <HeaderSearch />}
                    <div className={`shrink-0 text-sm text-ink-2 ${search ? '' : 'sm:ml-auto'}`}>
                        {page.props.user ? (
                            <span className="flex items-center gap-4">
                                <Link href="/accounts" className="py-1 hover:text-ink">
                                    Accounts
                                </Link>
                                <Link
                                    href="/logout"
                                    method="post"
                                    as="button"
                                    title={page.props.user}
                                    className="py-1 hover:text-ink"
                                >
                                    Sign out
                                </Link>
                            </span>
                        ) : (
                            <Link href="/login" className="py-1 hover:text-ink">
                                Sign in
                            </Link>
                        )}
                    </div>
                </div>
            </header>
            <main id="main" className="mx-auto flex max-w-7xl flex-col gap-5 px-4 py-6">
                {typeof toast === 'string' && (
                    <div role="status" className="rounded-md bg-accent-soft px-3 py-2 text-sm text-ink">
                        {toast}
                    </div>
                )}
                {!bare && (
                    <div className="flex flex-wrap items-start justify-between gap-3">
                        <div className="min-w-0">
                            <h1 className="text-xl font-semibold tracking-tight break-words">{title}</h1>
                            {intro && <div className="mt-1 max-w-prose text-sm text-ink-2">{intro}</div>}
                        </div>
                        {actions}
                    </div>
                )}
                {children}
            </main>
        </div>
    );
}

function HeaderSearch() {
    const field = useRef<HTMLInputElement>(null);
    useSearchKey(field);
    const submit = (event: FormEvent) => {
        event.preventDefault();
        router.get('/parts', { q: field.current?.value ?? '' });
    };
    return (
        <form onSubmit={submit} role="search" className="relative ml-auto hidden w-full max-w-64 md:block">
            <Icon name="search" className="absolute top-2 left-2.5 size-4 text-ink-3" />
            <input
                ref={field}
                type="search"
                aria-label="Search parts"
                placeholder="Search parts"
                className="h-8 w-full rounded-md border border-line-strong bg-panel pr-2 pl-8 text-sm placeholder:text-ink-3"
            />
        </form>
    );
}

/** `/` puts the cursor into the search field, unless something is being typed. */
export function useSearchKey(field: { current: HTMLInputElement | null }) {
    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            const target = event.target as HTMLElement;
            if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey) return;
            if (target.closest('input, textarea, select, dialog') || target.isContentEditable) return;
            event.preventDefault();
            field.current?.focus();
            field.current?.select();
        };
        document.addEventListener('keydown', onKey);
        return () => document.removeEventListener('keydown', onKey);
    }, [field]);
}
