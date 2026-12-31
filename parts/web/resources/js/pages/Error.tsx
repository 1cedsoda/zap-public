import { Link } from '@inertiajs/react';

import { linkClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';

type Props = { error: { status: number; message: string } };

const TITLES: Record<number, string> = {
    403: 'This page is not open to you',
    404: 'This page does not exist',
    419: 'The page was open for too long',
    429: 'Too many requests',
    500: 'Something went wrong',
    503: 'Out of service for a moment',
};

export default function Error({ error }: Props) {
    return (
        <AppLayout title={TITLES[error.status] ?? 'Something went wrong'}>
            <div className="flex flex-col gap-3 text-sm text-ink-2">
                <p>
                    {error.message} <span className="text-ink-3">(Error {error.status})</span>
                </p>
                <p>
                    <Link href="/parts" className={linkClass}>
                        Search for a part
                    </Link>
                </p>
            </div>
        </AppLayout>
    );
}
